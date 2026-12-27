internal import CRotaFFI
import Foundation

/// A call's decoded reply, handed from the queue that made the call to the main actor.
private struct CallReply: @unchecked Sendable {
    let result: Result<Any, FFICallError>
    /// Whether the call moved the core's state, which the interface then reads.
    let changed: Bool
    var refused: Bool { if case .failure = result { true } else { false } }

    init(_ raw: String?, method: String) {
        let envelope = raw.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) } as? [String: Any]
        changed = envelope?["changed"] != nil
        if let envelope {
            result = (envelope["error"] as? String).map { .failure(FFICallError(message: $0)) }
                ?? .success(envelope["ok"] ?? NSNull())
        } else {
            result = .failure(FFICallError(message: "Invalid FFI response for \(method)."))
        }
    }

    init(calling method: String, params encoded: String, on handle: OpaquePointer) {
        let raw = method.withCString { mPtr in
            encoded.withCString { pPtr in
                FFIJSON.string(taking: rota_scheduler_call(handle, mPtr, pPtr))
            }
        }
        self.init(raw, method: method)
    }
}

extension Scheduler {
    /// Queues a call at once, so calls run in the order they were made, and never on the main
    /// thread: the core may read long files, start processes or wait for a lock.
    private func submit(_ method: String, params: [String: Any], on queue: DispatchQueue?) -> AsyncStream<CallReply> {
        let (replies, reply) = AsyncStream.makeStream(of: CallReply.self)
        guard let rawHandle = handle else {
            reply.finish()
            return replies
        }
        var fullParams = params
        fullParams["seams"] = seamsDictionary()
        let encoded = FFIJSON.encodeParams(fullParams)
        nonisolated(unsafe) let handle = rawHandle
        (queue ?? actions).async {
            reply.yield(CallReply(calling: method, params: encoded, on: handle))
            reply.finish()
        }
        return replies
    }

    /// The reply, once the interface shows what the call changed. A refusal leaves its reason in
    /// `lastError` without moving the core's revision, so it is read here too.
    private func receive(_ replies: AsyncStream<CallReply>) async throws -> Any {
        for await reply in replies {
            if reply.changed || reply.refused { await refreshed() }
            return try reply.result.get()
        }
        throw FFICallError(message: "Scheduler is unavailable.")
    }

    func callRustAsync(_ method: String, params: [String: Any] = [:],
                       on queue: DispatchQueue? = nil) async throws -> Any {
        try await receive(submit(method, params: params, on: queue))
    }

    /// Queues a call whose caller may wait for its success or ignore it.
    @discardableResult
    func perform(_ method: String, params: [String: Any] = [:], on queue: DispatchQueue? = nil) -> Task<Bool, Never> {
        let replies = submit(method, params: params, on: queue)
        return Task { (try? await receive(replies)) != nil }
    }

    /// Waits on the calling thread, so only for what the core answers from memory.
    func callRustRaw(_ method: String, params: [String: Any] = [:], includeSeams: Bool = true) throws -> Any {
        guard let handle else { throw FFICallError(message: "Scheduler is unavailable.") }
        var fullParams = params
        if includeSeams {
            fullParams["seams"] = seamsDictionary()
        }
        let reply = CallReply(calling: method, params: FFIJSON.encodeParams(fullParams), on: handle)
        if reply.changed { refreshSnapshotFromRust() }
        return try reply.result.get()
    }

    public func routine(_ id: String) -> Routine? {
        routines.first { $0.id == id }
    }

    @discardableResult
    public func save(_ routine: Routine) -> Task<Bool, Never> {
        perform("saveRoutine", params: ["routine": FFIJSON.toJSONValue(routine) as Any])
    }

    @discardableResult
    public func setEnabled(_ enabled: Bool, for id: String) -> Task<Bool, Never> {
        // The switch moves at once; the core's state replaces this either way.
        if let index = routines.firstIndex(where: { $0.id == id }) { routines[index].enabled = enabled }
        return perform("setEnabled", params: ["id": id, "enabled": enabled])
    }

    @discardableResult
    public func delete(_ id: String) -> Task<Bool, Never> {
        perform("deleteRoutine", params: ["id": id])
    }

    @discardableResult
    public func run(_ routine: Routine, trigger: RunTrigger) -> Task<Bool, Never> {
        perform("runRoutine", params: [
            "routine": FFIJSON.toJSONValue(routine) as Any,
            "trigger": FFIJSON.toJSONValue(trigger) as Any
        ])
    }

    public func stop(_ routineID: String) {
        perform("stopRoutine", params: ["id": routineID])
    }

    public func stop(_ id: UUID) {
        perform("stopSession", params: ["id": id.uuidString])
    }

    public func stopAll() {
        perform("stopAll")
    }

    @discardableResult
    public func message(_ message: String, to record: RunRecord) -> Task<Bool, Never> {
        perform("messageEncoded", params: ["id": record.id.uuidString, "message": message])
    }

    /// Brings in what was said in a finished session outside Rota.
    public func syncSession(_ record: RunRecord) async {
        _ = try? await callRustAsync("syncSession", params: ["id": record.id.uuidString],
                                     on: .global(qos: .utility))
    }

    public func runStartedAt(_ record: RunRecord) -> Date? {
        isActive(record) ? runStarts[record.id] : nil
    }

    public func markRead(_ record: RunRecord) {
        guard record.isUnread else { return }
        perform("markRead", params: ["id": record.id.uuidString])
    }

    @discardableResult
    public func markUnread(_ record: RunRecord) -> Task<Bool, Never> {
        guard record.canMarkUnread else { return Task { false } }
        return perform("markUnread", params: ["id": record.id.uuidString])
    }

    @discardableResult
    public func setPinned(_ pinned: Bool, _ record: RunRecord) -> Task<Bool, Never> {
        perform("setPinned", params: ["id": record.id.uuidString, "pinned": pinned])
    }

    public var unreadCount: Int {
        _ = historyVersion
        return allRecords().filter(\.isUnread).count
    }

    public var attentionCount: Int {
        _ = historyVersion
        return allRecords().filter { $0.attention != nil }.count
    }

    public func dismissAttention(_ record: RunRecord) {
        perform("dismissAttention", params: ["id": record.id.uuidString])
    }

    public func notify(
        _ text: String,
        title: String?,
        session: String?,
        routineID: String?,
        needsReply: Bool
    ) throws -> RunRecord? {
        var params: [String: Any] = ["text": text, "needsReply": needsReply]
        if let title { params["title"] = title }
        if let session { params["session"] = session }
        if let routineID { params["routineID"] = routineID }
        do {
            let raw = try callRustRaw("notify", params: params)
            if raw is NSNull { return nil }
            return try FFIJSON.decode(RunRecord.self, from: raw)
        } catch let err as FFICallError {
            throw ControlError(err.message)
        }
    }

    public func answerQuestion(_ id: String, on record: RunRecord, answer: QuestionAnswer) async throws {
        do {
            _ = try await callRustAsync("answerQuestion", params: [
                "sessionID": record.id.uuidString,
                "questionID": id,
                "answer": FFIJSON.toJSONValue(answer) as Any
            ])
        } catch let err as FFICallError {
            throw ControlError(err.message)
        }
    }
}

extension Scheduler {
    public func allRecords() -> [RunRecord] {
        _ = historyVersion
        _ = routines
        if let cachedSessions { return cachedSessions }
        let sessions = routines.flatMap { records(for: $0.id) }.filter { !$0.isSkip }
            .sorted { $0.isMoreRecentlyActive(than: $1) }
        cachedSessions = sessions
        return sessions
    }

    public func records(for routineID: String) -> [RunRecord] {
        _ = historyVersion
        if let cached = cachedHistory[routineID] { return cached }
        let loaded = history.records(for: routineID)
        cachedHistory[routineID] = loaded
        return loaded
    }

    public func current(_ id: UUID, routineID: String? = nil) -> RunRecord? {
        if let running = active[id], routineID == nil || running.routineID == routineID {
            return running
        }
        let routineIDs = routineID.map { [$0] } ?? routines.map(\.id)
        for candidate in routineIDs {
            if let found = records(for: candidate).first(where: { $0.id == id }) {
                return found
            }
        }
        return nil
    }

    public func isActive(_ record: RunRecord) -> Bool {
        active[record.id] != nil
    }

    public func hasActiveSession(_ routineID: String) -> Bool {
        active.values.contains { $0.routineID == routineID }
    }

    public func activeRecord(for routineID: String) -> RunRecord? {
        active.values.filter { $0.routineID == routineID }.max {
            (runStarts[$0.id] ?? $0.startedAt, $0.id.uuidString)
                < (runStarts[$1.id] ?? $1.startedAt, $1.id.uuidString)
        }
    }

    public func isSurvivingSession(_ record: RunRecord) -> Bool {
        survivingSessions[record.id] != nil
    }

    func hasNativeConflict(_ record: RunRecord) -> Bool {
        guard let session = record.sessionID else { return false }
        let matches = { (other: RunRecord) in
            other.id != record.id && other.harness == record.harness && other.sessionID == session
        }
        return active.values.contains(where: matches) || survivingSessions.values.contains(where: matches)
    }

    public func canMessage(_ record: RunRecord) -> Bool {
        guard !openingTerminals.contains(record.id), survivingSessions[record.id] == nil,
              record.sessionID != nil, !hasNativeConflict(record) else { return false }
        let runningRecord = active[record.id]
        if runningRecord?.terminalState != nil { return false }
        let mode = runningRecord != nil ? record.launchMode ?? record.harness.launchMode : record.harness.launchMode
        return mode.capabilities.messages != .terminal
    }

    public func acceptsMessage(_ record: RunRecord) -> Bool {
        canMessage(record) && !record.hasBlockingQuestion
    }

    public func canConfigure(_ record: RunRecord) -> Bool {
        record.harness.isAgent && !isActive(record) && canMessage(record)
    }

    public func configure(_ record: RunRecord, model: String?, effort: String?) {
        var params: [String: Any] = ["id": record.id.uuidString]
        if let model { params["model"] = model }
        if let effort { params["effort"] = effort }
        perform("configureSession", params: params)
    }

    public func canDelete(_ record: RunRecord) -> Bool {
        guard !isActive(record),
              let stored = records(for: record.routineID).first(where: { $0.id == record.id }) else {
            return false
        }
        if stored.isLost { return true }
        return !isSurvivingSession(record) && stored.outcome != .running && stored.needsReconciliation != true
    }

    @discardableResult
    public func deleteSession(_ record: RunRecord) -> Task<Bool, Never> {
        perform(record.isLost ? "deleteLostSession" : "deleteSession", params: ["id": record.id.uuidString])
    }

    private func canStartFrom(_ record: RunRecord) -> Bool {
        !record.isSkip && record.outcome != .running && routine(record.routineID) != nil
            && !isActive(record) && !isSurvivingSession(record)
            && !openingTerminals.contains(record.id) && !hasNativeConflict(record)
    }

    public func canRestart(_ record: RunRecord) -> Bool {
        record.harness.isAgent && canStartFrom(record)
    }

    public func restart(_ record: RunRecord, with harness: Harness) async -> RunRecord? {
        guard let raw = try? await callRustAsync("restart", params: [
            "id": record.id.uuidString,
            "harness": harness.rawValue
        ]) else { return nil }
        return try? FFIJSON.decode(RunRecord.self, from: raw)
    }

    public func canDiscuss(_ record: RunRecord) -> Bool {
        record.harness == .shell && canStartFrom(record)
    }

    public func discussions(of record: RunRecord) -> [RunRecord] {
        records(for: record.routineID).filter { $0.discussedSessionID == record.id }
    }

    public func discuss(
        _ record: RunRecord,
        with harness: Harness,
        model: String? = nil,
        effort: String? = nil,
        message: String
    ) async -> RunRecord? {
        var params: [String: Any] = [
            "id": record.id.uuidString,
            "harness": harness.rawValue,
            "prompt": message
        ]
        if let model { params["model"] = model }
        if let effort { params["effort"] = effort }
        guard let raw = try? await callRustAsync("discuss", params: params) else { return nil }
        return try? FFIJSON.decode(RunRecord.self, from: raw)
    }

    /// Whether Open in Terminal is worth offering; opening it finds out where the session is.
    public func opensInTerminal(_ record: RunRecord) -> Bool {
        if isSurvivingSession(record) { return true }
        if let running = active[record.id] {
            switch running.launchMode ?? running.harness.launchMode {
            case .claudeInteractive, .screen, .terminal: return true
            case .claudeStream, .codexDaemon, .grokACP, .antigravityStream, .piRPC: return false
            }
        }
        return record.harness.isAgent && record.sessionID != nil && !hasNativeConflict(record)
    }

    public func terminalCommand(for record: RunRecord) async -> (executable: String, arguments: [String])? {
        guard let raw = try? await callRustAsync("terminalCommand", params: [
            "record": FFIJSON.toJSONValue(record) as Any
        ]) as? [String: Any], let exe = raw["executable"] as? String,
              let args = raw["arguments"] as? [String] else { return nil }
        return (exe, args)
    }

    public func continueInTerminal(_ record: RunRecord) async -> Bool {
        (try? await callRustAsync("continueInTerminal", params: ["id": record.id.uuidString])) != nil
    }

    public static func parseCalendarAnchor(_ text: String, calendar: Calendar = .current) -> Date? {
        guard let iso = try? FFIBridge.callCore(String?.self, "calendar.parseAnchor", params: [
            "text": text,
            "timeZone": calendar.timeZone.identifier
        ]) else {
            return nil
        }
        return FFIDateCoding.parse(iso)
    }

    public func control(_ method: String, _ params: [String: Any]) -> Result<Any, ControlError> {
        do {
            let val = try callRustRaw("controlRequest", params: [
                "method": method,
                "params": params
            ])
            return .success(val)
        } catch let err as FFICallError {
            return .failure(ControlError(err.message))
        } catch {
            return .failure(ControlError(error.localizedDescription))
        }
    }
}
