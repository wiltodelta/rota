import Foundation

public enum RunTrigger: String, Codable, Sendable {
    case scheduled
    /// A slot missed while the Mac slept or Rota was closed, run late once.
    case catchUp
    case manual
}

public enum RunOutcome: Codable, Equatable, Sendable {
    case running
    case succeeded
    case failed(exitCode: Int32)
    case timedOut
    case cancelled
    /// The app quit or crashed while the run was in flight.
    case interrupted
    case launchFailed(String)
    case skipped(String)

    public var title: String {
        switch self {
        case .running: return "Running"
        case .succeeded: return "Completed"
        case .failed(let code): return "Failed (exit \(code))"
        case .timedOut: return "Timed out"
        case .cancelled: return "Stopped"
        case .interrupted: return "Interrupted"
        case .launchFailed(let reason): return "Could not start: \(reason)"
        case .skipped(let reason): return "Skipped: \(reason)"
        }
    }

    /// Worth a notification: the routine did not do its work and nobody stopped it on purpose.
    public var isFailure: Bool {
        switch self {
        case .failed, .timedOut, .interrupted, .launchFailed, .skipped: return true
        case .running, .succeeded, .cancelled: return false
        }
    }
}

public enum TerminalState: String, Codable, Sendable {
    case waiting
    case working
}

public struct RunRecord: Codable, Identifiable, Equatable, Sendable {
    public var id: UUID
    public var routineID: String
    public var trigger: RunTrigger
    public var harness: Harness
    /// Execution provenance, absent in records written before capability tracking.
    public var launchMode: LaunchMode?
    public var executablePath: String?
    public var cliVersion: String?
    public var serverVersion: String?
    public var executionID: UUID?
    public var needsReconciliation: Bool?
    /// The files Rota reconnects through are gone, so only the user can release the session.
    public var logsMissing: Bool?
    /// Explicit model and effort requested when this session started; absent in old records or for CLI defaults.
    public var model: String?
    public var effort: String?
    /// The session configuration reported by the harness, rather than a current CLI default.
    public var reportedModel: String?
    public var reportedModelTitle: String?
    public var reportedEffort: String?
    /// The configuration each run reported, keyed by its first transcript item, so earlier answers
    /// keep their model after the session continues on another one.
    public var configurations: [ConfigurationMark]?
    public var startedAt: Date
    public var endedAt: Date?
    /// Most recent conversation activity, independent of opening or reading the session.
    public var updatedAt: Date?

    public var lastActivityAt: Date { max(updatedAt ?? startedAt, endedAt ?? startedAt) }
    /// Shared display order; UUID only breaks ties after both dates match.
    public func isMoreRecentlyActive(than other: RunRecord) -> Bool {
        if lastActivityAt != other.lastActivityAt { return lastActivityAt > other.lastActivityAt }
        if startedAt != other.startedAt { return startedAt > other.startedAt }
        return id.uuidString > other.id.uuidString
    }

    public var outcome: RunOutcome
    public var logPath: String?
    /// The harness session, for harnesses whose runs can be reopened to chat.
    public var sessionID: String?
    /// Set once the conversation went on outside Rota after this run; how far Rota has read it.
    public var nativeOffset: UInt64?
    /// The root request carried across harness restarts, so handoff prompts never nest.
    public var originalRequest: String?
    /// The Shell session this agent session was started to discuss.
    public var discussedSessionID: UUID?
    /// When the user last looked at the session; it is unread if it ended after that.
    public var readAt: Date?
    /// Kept at the top of the sessions, and in history past the limit, until the user unpins it.
    public var pinned: Bool?
    public var isPinned: Bool { pinned == true }
    /// What the session asked the user through `rota notify --needs-reply`, until
    /// the user answers in its chat or dismisses it.
    public var attention: String?
    public var questions: [AgentQuestion]?
    public var hasBlockingQuestion: Bool { questions?.contains { $0.replyViaMessage != true } == true }

    /// A suspended provider must receive its RPC reply before async answers can steer the session.
    public var nextQuestion: AgentQuestion? {
        questions?.first { $0.replyViaMessage != true } ?? questions?.first
    }

    /// How many times Rota continued this session on its own after the Mac slept
    /// or shut down in the middle of it (`Scheduler.resumeLimit` at most).
    public var resumes: Int?
    /// Present for terminal-owned continuations, including interrupted ones.
    public var terminalState: TerminalState?
    /// Whether the user has written into this session, ending a quiet routine's failure-only mode.
    public var userInteracted: Bool?

    public var hasUserInteraction: Bool { userInteracted == true }

    /// A finished turn that asked something is not done from the user's side.
    public var awaitsReply: Bool { outcome == .succeeded && questions?.isEmpty == false }

    public var needsAttention: Bool { attention != nil || questions?.isEmpty == false }

    /// Active runs, sessions awaiting user input, and non-skip failures stay visible individually.
    public var isProminent: Bool {
        outcome == .running || isReconnecting || needsAttention || (showsFailure && !isSkip)
    }

    /// Rota lost the connection to a native session that may still be working, and holds
    /// deletes, restarts and messages until it reconnects.
    public var isReconnecting: Bool { needsReconciliation == true && outcome != .running }

    /// A lost session Rota cannot reconnect to unless its log files return; the user may delete it.
    public var isLost: Bool { isReconnecting && logsMissing == true }

    /// A failure to show as one; a lost connection being retried is not.
    public var showsFailure: Bool { outcome.isFailure && !isReconnecting }

    public static let reconnectingHelp = "Rota lost the connection to this session and is reconnecting. "
        + "This becomes available once the session is back."

    /// How a catch-up run reads everywhere: its slot was missed, and it ran late.
    public static let lateTitle = "Run late"

    public var statusTitle: String {
        if isReconnecting { return "Reconnecting" }
        if awaitsReply { return "Needs your reply" }
        guard outcome == .running, let terminalState else { return outcome.title }
        return terminalState == .working ? "Working in Terminal" : "Waiting in Terminal"
    }

    /// Compact status label for list rows and schedule calendar entries.
    public func compactStatusTitle(canMessage: Bool) -> String {
        if questions?.isEmpty == false { return "Needs your reply" }
        if attention != nil { return canMessage ? "Needs your reply" : "Needs your attention" }
        if case .launchFailed = outcome { return "Couldn't start" }
        if case .skipped = outcome { return "Skipped" }
        return statusTitle
    }

    /// A slot that did not run: a note in the routine's history, not a session.
    public var isSkip: Bool {
        if case .skipped = outcome { return true }
        return false
    }

    /// A session that ran and ended, which the read mark applies to.
    public var isFinishedSession: Bool {
        outcome != .running && !isSkip && endedAt != nil
    }

    /// Finished since the user last opened it, so the sidebar marks it.
    public var isUnread: Bool {
        guard isFinishedSession, let endedAt else { return false }
        return readAt.map { $0 < endedAt } ?? true
    }

    /// Finished and read, so the user can set it aside as unread until they handle it.
    public var canMarkUnread: Bool { isFinishedSession && !isUnread }

    public init(id: UUID = UUID(), routineID: String, trigger: RunTrigger, harness: Harness,
                startedAt: Date, endedAt: Date? = nil, outcome: RunOutcome, logPath: String? = nil) {
        self.id = id
        self.routineID = routineID
        self.trigger = trigger
        self.harness = harness
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.outcome = outcome
        self.logPath = logPath
    }
}

/// A run's reported model and effort, from the transcript item `fromItem` on.
public struct ConfigurationMark: Codable, Equatable, Sendable {
    public var fromItem: Int
    public var model: String?
    public var modelTitle: String?
    public var effort: String?
}

extension ConfigurationMark {
    /// Whether answers under either mark carry the same label.
    func labels(like other: ConfigurationMark) -> Bool {
        model == other.model && modelTitle == other.modelTitle && effort == other.effort
    }
}

extension RunRecord {
    /// What the current run reported, as a mark from transcript item `start` on; a session from before
    /// reports falls back to the model and effort it asked for.
    func reportedMark(from start: Int) -> ConfigurationMark {
        ConfigurationMark(fromItem: start, model: reportedModel ?? model, modelTitle: reportedModelTitle,
                          effort: reportedEffort ?? effort)
    }

    /// The configuration the answer with transcript id `item` ran on; nil before any mark.
    public func configuration(at item: Int) -> ConfigurationMark? {
        configurations?.last { $0.fromItem <= item }
    }
}
