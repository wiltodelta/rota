internal import CRotaFFI
import Foundation
import Observation
import os

@MainActor
public protocol RunNotifying {
    func runEnded(_ record: RunRecord, routine: Routine)
    func routinePaused(_ routine: Routine, failures: Int)
    func routineAdded(_ routine: Routine)
    func sessionNotified(_ record: RunRecord?, routine: Routine?, title: String?, text: String, needsReply: Bool)
}

public extension RunNotifying {
    func routineAdded(_ routine: Routine) {}
    func sessionNotified(_ record: RunRecord?, routine: Routine?, title: String?, text: String, needsReply: Bool) {}
}

struct SchedulerSnapshotPayload: Decodable, Sendable {
    var revision: UInt64
    var routines: [Routine]
    var active: [String: RunRecord]
    var survivingSessions: [String: RunRecord]
    var openingTerminals: [String]
    var runStarts: [String: Date]
    /// Changes for a routine whenever its stored history does.
    var historyRevisions: [String: UInt64]
    var lastError: String?
}

private struct RevisionEventPayload: Decodable {
    var revision: UInt64
}

private struct WeakSchedulerBox: @unchecked Sendable {
    weak var scheduler: Scheduler?
}

private let schedulerCallbacks = FFICallbackRegistry<WeakSchedulerBox>()

private func schedulerEventTrampoline(
    ctx: UInt,
    kind: UInt32,
    payloadPtr: UnsafePointer<CChar>?
) {
    let payload = payloadPtr.map { String(cString: $0) } ?? "{}"
    DispatchQueue.main.async {
        MainActor.assumeIsolated {
            schedulerCallbacks.lookup(ctx)?.scheduler?.handleRustEvent(kind: kind, payloadJSON: payload)
        }
    }
}

/// Owns scheduled routines and sessions, delegating execution, persistence and resilience to `rota-core`.
@MainActor
@Observable
public final class Scheduler {
    static let log = Logger(subsystem: "com.wiltodelta.rota", category: "scheduler")

    public internal(set) var routines: [Routine] = [] {
        didSet { cachedSessions = nil }
    }
    public internal(set) var active: [UUID: RunRecord] = [:]
    public internal(set) var historyVersion = 0 {
        didSet { cachedSessions = nil }
    }
    public var lastError: String? {
        didSet {
            guard !suppressErrorSync, lastError != oldValue else { return }
            _ = try? callRustRaw("setLastError", params: ["error": lastError as Any], includeSeams: false)
        }
    }

    @ObservationIgnored private var hasCustomNow = false
    @ObservationIgnored public var now: () -> Date = Date.init {
        didSet { hasCustomNow = true }
    }
    @ObservationIgnored public var calendar = Calendar.current
    @ObservationIgnored public var executable: (Harness) -> String = { $0.defaultExecutable() }
    @ObservationIgnored public var isOnline: () -> Bool = { true }
    @ObservationIgnored public var claudeInteractive: () -> Bool = { false }
    @ObservationIgnored public var notifier: RunNotifying?
    @ObservationIgnored public var commandPath: String?
    @ObservationIgnored public let history: RunHistory
    @ObservationIgnored var cachedHistory: [String: [RunRecord]] = [:]
    @ObservationIgnored var cachedSessions: [RunRecord]?
    @ObservationIgnored private var historyRevisions: [String: UInt64] = [:]

    @ObservationIgnored var survivingSessions: [UUID: RunRecord] = [:]
    @ObservationIgnored var openingTerminals: Set<UUID> = []
    @ObservationIgnored var runStarts: [UUID: Date] = [:]

    @ObservationIgnored nonisolated(unsafe) var handle: OpaquePointer?
    @ObservationIgnored nonisolated(unsafe) private var callbackToken: UInt = 0
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored var lastAppliedRevision: UInt64 = 0
    @ObservationIgnored private var refreshing = false
    @ObservationIgnored private var refreshAgain = false
    @ObservationIgnored private var afterRefresh: [() -> Void] = []
    @ObservationIgnored private var suppressErrorSync = false
    /// What the user asked for, one call at a time and in the order they asked.
    @ObservationIgnored let actions = DispatchQueue(label: "com.wiltodelta.rota.actions", qos: .userInitiated)
    /// The periodic work, apart from `actions` so neither waits for the other.
    @ObservationIgnored private let upkeep = DispatchQueue(label: "com.wiltodelta.rota.upkeep")
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var ticking = false

    public init(location: StorageLocation, launcher: RoutineLaunching) {
        history = RunHistory(location: location)
        let token = schedulerCallbacks.register(WeakSchedulerBox(scheduler: self))
        callbackToken = token
        var errPtr: UnsafeMutablePointer<CChar>?
        let realLauncher = launcher is ProcessLauncher
        let created = location.root.path.withCString { rootPtr in
            location.logs.path.withCString { logsPtr in
                rota_scheduler_create(rootPtr, logsPtr, realLauncher, token, schedulerEventTrampoline, &errPtr)
            }
        }
        handle = created
        if created == nil {
            let msg = FFIJSON.string(taking: errPtr) ?? "Could not initialize scheduler."
            suppressErrorSync = true
            lastError = msg
            suppressErrorSync = false
            Self.log.error("\(msg, privacy: .public)")
        } else {
            refreshSnapshotFromRust()
        }
    }

    deinit {
        if callbackToken != 0 {
            schedulerCallbacks.unregister(callbackToken)
        }
        if let handle {
            rota_scheduler_free(handle)
        }
    }

    /// Recovers what the last launch left and begins the schedule, then calls `ready`.
    public func start(ready: @escaping @MainActor () -> Void = {}) {
        let recovery = perform("start")
        starting = Task {
            _ = await recovery.value
            startTimer()
            ready()
        }
    }

    private func startTimer() {
        timer?.invalidate()
        let nextTimer = Timer(timeInterval: 30, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(nextTimer, forMode: .common)
        timer = nextTimer
    }

    public func tick() {
        // A slow check makes the next one late, never a second one beside it.
        guard !ticking else { return }
        ticking = true
        let check = perform("tick", on: upkeep)
        Task {
            _ = await check.value
            ticking = false
        }
    }

    public func systemWillSleep() {
        _ = try? callRustRaw("systemWillSleep")
    }

    public func networkBecameAvailable() {
        Task {
            await starting?.value
            perform("networkBecameAvailable", on: upkeep)
        }
    }

    func seamsDictionary() -> [String: Any] {
        var exeMap: [String: String] = [:]
        for harness in Harness.allCases {
            exeMap[harness.rawValue] = executable(harness)
        }
        var seams: [String: Any] = [
            "executables": exeMap,
            "claudeInteractive": claudeInteractive(),
            "online": isOnline(),
            "timeZone": calendar.timeZone.identifier,
            "commandPath": commandPath as Any
        ]
        seams["now"] = hasCustomNow ? FFIDateCoding.format(now()) : NSNull()
        return seams
    }

    func refreshSnapshotFromRust() {
        guard let handle, let snap = Self.readSnapshot(handle) else { return }
        applySnapshot(snap)
    }

    private nonisolated static func readSnapshot(_ handle: OpaquePointer) -> SchedulerSnapshotPayload? {
        FFIJSON.string(taking: rota_scheduler_snapshot(handle)).flatMap {
            try? FFIJSON.decoder.decode(SchedulerSnapshotPayload.self, from: Data($0.utf8))
        }
    }

    /// Reads and decodes off the main thread, so a burst of session updates never holds up the
    /// interface; changes that arrive meanwhile are read together once more. `then` runs once the
    /// state is at least as new as this call.
    private func scheduleRefresh(then: (() -> Void)? = nil) {
        if let then { afterRefresh.append(then) }
        guard !refreshing else {
            refreshAgain = true
            return
        }
        refreshing = true
        Task {
            repeat {
                refreshAgain = false
                let ready = afterRefresh
                afterRefresh = []
                await refreshInBackground()
                ready.forEach { $0() }
            } while refreshAgain
            refreshing = false
        }
    }

    /// Returns once the state is at least as new as this call.
    func refreshed() async {
        await withCheckedContinuation { done in
            scheduleRefresh { done.resume() }
        }
    }

    func refreshInBackground() async {
        guard let handle else { return }
        nonisolated(unsafe) let sendableHandle = handle
        let history = history
        let known = historyRevisions
        let cached = Set(cachedHistory.keys)
        let refreshed = await Task.detached(priority: .userInitiated) {
            () -> (SchedulerSnapshotPayload, [String: [RunRecord]])? in
            guard let snap = Self.readSnapshot(sendableHandle) else { return nil }
            // Read after the snapshot, so the records are at least as new as its revisions.
            var records: [String: [RunRecord]] = [:]
            for (id, revision) in snap.historyRevisions where known[id] != revision && cached.contains(id) {
                records[id] = history.records(for: id)
            }
            return (snap, records)
        }.value
        guard let (snap, records) = refreshed else { return }
        applySnapshot(snap, records: records)
    }

    /// Drops the cached history of each changed or deleted routine, or replaces it with the
    /// `records` already read for it.
    private func updateHistory(_ snap: SchedulerSnapshotPayload, records: [String: [RunRecord]]) {
        let revisions = snap.historyRevisions
        let ids = Set(snap.routines.map(\.id))
        for id in Array(cachedHistory.keys) where !ids.contains(id) || revisions[id] != historyRevisions[id] {
            cachedHistory[id] = ids.contains(id) ? records[id] : nil
        }
        historyRevisions = revisions
    }

    private static func mapUUIDKeys<Value>(_ raw: [String: Value]) -> [UUID: Value] {
        var mapped: [UUID: Value] = [:]
        for (key, val) in raw {
            if let uuid = UUID(uuidString: key) { mapped[uuid] = val }
        }
        return mapped
    }

    func applySnapshot(_ snap: SchedulerSnapshotPayload, records: [String: [RunRecord]] = [:]) {
        // A call's reply can arrive after a revision event already applied a newer snapshot.
        guard snap.revision >= lastAppliedRevision else { return }
        let revisionBumped = snap.revision != lastAppliedRevision
        lastAppliedRevision = snap.revision
        updateHistory(snap, records: records)
        if routines != snap.routines { routines = snap.routines }
        let nextActive = Self.mapUUIDKeys(snap.active)
        if active != nextActive { active = nextActive }
        survivingSessions = Self.mapUUIDKeys(snap.survivingSessions)
        openingTerminals = Set(snap.openingTerminals.compactMap(UUID.init(uuidString:)))
        runStarts = Self.mapUUIDKeys(snap.runStarts)
        if lastError != snap.lastError {
            suppressErrorSync = true
            lastError = snap.lastError
            suppressErrorSync = false
        }
        if revisionBumped { historyVersion += 1 }
    }

    func handleRustEvent(kind: UInt32, payloadJSON: String) {
        if kind == ROTA_EVENT_REVISION_CHANGED.rawValue {
            if let rev = try? FFIJSON.decoder.decode(RevisionEventPayload.self, from: Data(payloadJSON.utf8)),
               rev.revision <= lastAppliedRevision {
                return
            }
            scheduleRefresh()
            return
        }
        scheduleRefresh { [weak self] in
            guard let dict = (try? JSONSerialization.jsonObject(with: Data(payloadJSON.utf8))) as? [String: Any] else {
                return
            }
            self?.deliverNotificationEvent(kind: kind, dict: dict)
        }
    }

    private func deliverNotificationEvent(kind: UInt32, dict: [String: Any]) {
        switch kind {
        case ROTA_EVENT_RUN_ENDED.rawValue:
            if let recObj = dict["record"], let routObj = dict["routine"],
               let rec = try? FFIJSON.decode(RunRecord.self, from: recObj),
               let rout = try? FFIJSON.decode(Routine.self, from: routObj) {
                notifier?.runEnded(rec, routine: rout)
            }
        case ROTA_EVENT_ROUTINE_PAUSED.rawValue:
            if let routObj = dict["routine"],
               let rout = try? FFIJSON.decode(Routine.self, from: routObj),
               let count = dict["failures"] as? Int {
                notifier?.routinePaused(rout, failures: count)
            }
        case ROTA_EVENT_ROUTINE_ADDED.rawValue:
            if let routObj = dict["routine"],
               let rout = try? FFIJSON.decode(Routine.self, from: routObj) {
                notifier?.routineAdded(rout)
            }
        case ROTA_EVENT_SESSION_NOTIFIED.rawValue:
            let rec = dict["record"].flatMap { try? FFIJSON.decode(RunRecord.self, from: $0) }
            let rout = dict["routine"].flatMap { try? FFIJSON.decode(Routine.self, from: $0) }
            let title = dict["title"] as? String
            let text = dict["text"] as? String ?? ""
            let needsReply = dict["needsReply"] as? Bool ?? false
            notifier?.sessionNotified(rec, routine: rout, title: title, text: text, needsReply: needsReply)
        default:
            break
        }
    }
}
