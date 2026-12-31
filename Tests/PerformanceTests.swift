@testable import RotaCore
import XCTest

/// What keeps the interface responsive: narrow history reads, a bounded live chat and stall evidence.
@MainActor
final class PerformanceTests: XCTestCase {
    private final class UnusedLauncher: RoutineLaunching {
        func launch(_ spec: LaunchSpec, events: RunEvents) throws -> RunControl {
            fatalError("UnusedLauncher must never be invoked")
        }
    }

    private func temporaryFolder() throws -> URL {
        let folder = URL(fileURLWithPath: "/tmp/rota-perf-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }

    /// Two routines with one finished, read session each.
    private func scheduler(in folder: URL) async throws -> (Scheduler, [RunRecord]) {
        let location = StorageLocation(root: folder, logs: folder.appendingPathComponent("Logs"))
        let scheduler = Scheduler(location: location, launcher: UnusedLauncher())
        var records: [RunRecord] = []
        for id in ["first", "second"] {
            let saved = await scheduler.save(Routine(id: id, name: id, workingDirectory: folder.path,
                                                     schedule: "0 9 * * *", harness: .shell, enabled: false,
                                                     prompt: "true")).value
            XCTAssertTrue(saved)
            var record = RunRecord(routineID: id, trigger: .manual, harness: .shell,
                                   startedAt: Date().addingTimeInterval(-60),
                                   endedAt: Date().addingTimeInterval(-30), outcome: .succeeded)
            record.readAt = Date()
            try scheduler.history.upsert(record)
            records.append(record)
        }
        XCTAssertEqual(scheduler.allRecords().count, 2)
        return (scheduler, records)
    }

    /// Adds a session behind the scheduler's back, so only a reread shows it.
    private func addHidden(to routineID: String, _ scheduler: Scheduler) throws {
        try scheduler.history.upsert(RunRecord(routineID: routineID, trigger: .manual, harness: .shell,
                                               startedAt: Date(), endedAt: Date(), outcome: .succeeded))
    }

    func testAChangeRereadsOnlyItsRoutinesHistory() async throws {
        let (scheduler, records) = try await scheduler(in: temporaryFolder())
        try addHidden(to: "first", scheduler)
        try addHidden(to: "second", scheduler)

        let marked = await scheduler.markUnread(records[0]).value
        XCTAssertTrue(marked)

        XCTAssertEqual(scheduler.records(for: "first").count, 2)
        XCTAssertEqual(scheduler.records(for: "second").count, 1, "an unchanged routine keeps its cached history")
        XCTAssertEqual(scheduler.allRecords().first { $0.id == records[0].id }?.isUnread, true)
    }

    func testPinningReachesTheSessionList() async throws {
        let (scheduler, records) = try await scheduler(in: temporaryFolder())
        let pinned = await scheduler.setPinned(true, records[0]).value
        XCTAssertTrue(pinned)
        XCTAssertEqual(scheduler.allRecords().filter(\.isPinned).map(\.id), [records[0].id])
        let unpinned = await scheduler.setPinned(false, records[0]).value
        XCTAssertTrue(unpinned)
        XCTAssertFalse(scheduler.allRecords().contains(where: \.isPinned))
    }

    func testAChangeFromOutsideTheInterfaceArrives() async throws {
        let folder = try temporaryFolder()
        let (scheduler, records) = try await scheduler(in: folder)
        let socket = folder.appendingPathComponent("rota.sock")
        let server = ControlServer(socket: socket, scheduler: scheduler)
        try server.start()
        defer { server.stop() }

        let id = records[0].id.uuidString
        try await Task.detached {
            _ = try ControlClient.call("sessions.markUnread", ["id": "first", "session": id],
                                       socket: socket, timeout: 5)
        }.value
        await scheduler.refreshInBackground()

        XCTAssertNotNil(scheduler.cachedHistory["first"], "the background refresh already read the changed history")
        XCTAssertEqual(scheduler.allRecords().first { $0.id == records[0].id }?.isUnread, true)
    }

    private final class Recorder: RunNotifying {
        var notified: (RunRecord?) -> Void = { _ in }
        func runEnded(_ record: RunRecord, routine: Routine) {}
        func routinePaused(_ routine: Routine, failures: Int) {}
        func sessionNotified(_ record: RunRecord?, routine: Routine?, title: String?, text: String,
                             needsReply: Bool) { notified(record) }
    }

    func testANotificationArrivesOnceItsStateHas() async throws {
        let (scheduler, records) = try await scheduler(in: temporaryFolder())
        let recorder = Recorder()
        scheduler.notifier = recorder
        let arrived = expectation(description: "the notification is delivered")
        recorder.notified = { record in
            XCTAssertEqual(record?.id, records[0].id)
            XCTAssertNotNil(scheduler.current(records[0].id)?.attention)
            arrived.fulfill()
        }
        _ = try scheduler.notify("Please look", title: nil, session: records[0].id.uuidString,
                                 routineID: "first", needsReply: true)
        await fulfillment(of: [arrived], timeout: 30)
    }

    /// The core can be busy for seconds; the interface must stay free while it is.
    func testABusyCoreNeverHoldsTheMainThread() async throws {
        let (scheduler, records) = try await scheduler(in: temporaryFolder())
        let busy = DispatchSemaphore(value: 0)
        scheduler.actions.async { busy.wait() }

        let marked = scheduler.markUnread(records[0])
        let message = scheduler.message("Hello", to: records[0])
        scheduler.stop("first")
        scheduler.setEnabled(true, for: "first")
        XCTAssertEqual(scheduler.routine("first")?.enabled, true, "the switch moves at once")
        XCTAssertEqual(scheduler.current(records[0].id)?.isUnread, false, "nothing ran yet")

        busy.signal()
        let (unread, delivered) = await (marked.value, message.value)
        XCTAssertTrue(unread)
        XCTAssertFalse(delivered, "a shell session takes no message")
        XCTAssertEqual(scheduler.current(records[0].id)?.isUnread, true)
    }

    /// The caller shows the reason as soon as it learns of the refusal, so the reason is there by then.
    func testARefusedSaveLeavesItsReason() async throws {
        let folder = try temporaryFolder()
        let (scheduler, _) = try await scheduler(in: folder)
        let routine = try XCTUnwrap(scheduler.routine("first"))
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: folder.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path) }
        let saved = await scheduler.save(routine).value
        XCTAssertFalse(saved)
        XCTAssertTrue((scheduler.lastError ?? "").hasPrefix("Couldn't save routines"), scheduler.lastError ?? "nil")
    }

    func testADeletedRoutineLeavesNoCachedHistory() async throws {
        let (scheduler, _) = try await scheduler(in: temporaryFolder())
        let deleted = await scheduler.delete("first").value
        XCTAssertTrue(deleted)
        XCTAssertNil(scheduler.cachedHistory["first"])
        XCTAssertNotNil(scheduler.cachedHistory["second"])
    }

    func testAFollowedChatDropsItsOldMessagesAndLoadsThemAgain() async throws {
        let log = try temporaryFolder().appendingPathComponent("live.log")
        FileManager.default.createFile(atPath: log.path, contents: nil)
        let journal = RunJournal(output: try FileHandle(forWritingTo: log),
                                 events: RunEvents(session: { _ in }, finished: { _ in }),
                                 transcript: try TranscriptJournal(log: log, resuming: false, logSize: 0))
        func write(_ range: Range<Int>) { for index in range { journal.record(.user, "Message \(index)") } }
        write(0..<10)
        let reader = TranscriptSessionReader()
        let opened = await reader.read(log: log, shell: false, finished: false, trimming: true)
        XCTAssertEqual(opened.items.count, 10)

        write(10..<(10 + TranscriptSessionReader.growthLimit))
        let grown = await reader.read(log: log, shell: false, finished: false, trimming: true)
        XCTAssertEqual(grown.items.count, 10 + TranscriptSessionReader.growthLimit)
        let reading = await reader.read(log: log, shell: false, finished: false)
        XCTAssertEqual(reading.items.count, grown.items.count, "a chat being read further up keeps its messages")

        let trimmed = await reader.read(log: log, shell: false, finished: false, trimming: true)
        XCTAssertEqual(trimmed.items, Array(grown.items.suffix(50)))
        XCTAssertTrue(trimmed.hasEarlier)
        let earlier = await reader.read(log: log, shell: false, finished: false, earlier: true)
        XCTAssertEqual(earlier.items, Array(grown.items.suffix(100)))

        let finished = await reader.read(log: log, shell: false, finished: true)
        journal.record(.user, "Said outside Rota")
        let continued = await reader.read(log: log, shell: false, finished: true)
        XCTAssertEqual(continued.items.dropLast(), finished.items[...], "a finished chat keeps what it showed")
        XCTAssertEqual(continued.items.last?.text, "Said outside Rota")
    }

    /// The core sends only changed texts, so later reads must still match a fresh one.
    func testLaterReadsMatchAFreshOne() async throws {
        let log = try temporaryFolder().appendingPathComponent("live.log")
        FileManager.default.createFile(atPath: log.path, contents: nil)
        let journal = RunJournal(output: try FileHandle(forWritingTo: log),
                                 events: RunEvents(session: { _ in }, finished: { _ in }),
                                 transcript: try TranscriptJournal(log: log, resuming: false, logSize: 0))
        for index in 0..<60 { journal.record(index % 2 == 0 ? .user : .output, "Text \(index)") }
        let reader = TranscriptSessionReader()
        _ = await reader.read(log: log, shell: false, finished: false)
        _ = await reader.read(log: log, shell: false, finished: false, earlier: true)
        journal.record(.agent, "Answer")
        let later = await reader.read(log: log, shell: false, finished: false)

        var fresh = TranscriptReader()
        let whole = fresh.read(log: log)
        XCTAssertEqual(later.items, whole.items)
        XCTAssertEqual(later.items.count, 61)
    }

    func testALongStallAsksForOneStack() throws {
        var probes = PerformanceProbeState()
        let probe = try XCTUnwrap(probes.begin(at: 10))
        XCTAssertFalse(probes.needsStack(at: 11.9))
        XCTAssertTrue(probes.needsStack(at: 12))
        XCTAssertFalse(probes.needsStack(at: 20))
        _ = probes.finish(probe, at: 21)
        XCTAssertFalse(probes.needsStack(at: 30))
        _ = probes.begin(at: 30)
        XCTAssertTrue(probes.needsStack(at: 33))
    }

    func testStallStacksHideTheHomeFolderAndKeepTheNewest() throws {
        let folder = try temporaryFolder()
        let stacks = StallStacks(directory: folder)
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        for index in 0..<(StallStacks.kept + 2) {
            try stacks.store("Path: \(home)/Rota.app", at: Date(timeIntervalSince1970: Double(index)))
        }
        let names = try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted()
        XCTAssertEqual(names.count, StallStacks.kept)
        XCTAssertEqual(names.first, "stall-1970-01-01T00-00-02Z.txt")
        let saved = folder.appendingPathComponent(names[0])
        XCTAssertEqual(try String(contentsOf: saved, encoding: .utf8), "Path: ~/Rota.app")
        let mode = try FileManager.default.attributesOfItem(atPath: saved.path)[.posixPermissions] as? Int
        XCTAssertEqual(mode, 0o600)
    }
}
