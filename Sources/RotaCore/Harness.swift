import Foundation

/// How a run is started and watched. Each keeps the run open to the user while it works.
public enum LaunchMode: Codable, Equatable, Sendable {
    /// `claude -p` with stream-json in and out; Rota writes into the session.
    case claudeStream
    /// An interactive `claude` in a detached `screen`; Rota reads its transcript and types into it.
    case claudeInteractive
    /// A thread on Codex's shared app-server daemon; Rota steers it with `turn/steer`.
    case codexDaemon
    /// A session on Grok's shared leader over ACP; Rota sends it prompts.
    case grokACP
    /// Antigravity stream-json on stdin and stdout.
    case antigravityStream
    /// `pi --mode rpc` with JSONL commands on stdin and events on stdout; Rota steers it with `prompt`.
    case piRPC
    /// A detached `screen` session the user attaches to with `screen -r`.
    case screen
    /// A native CLI continuation whose persisted transcript Rota follows.
    case terminal(Harness)

    var recordsInitialPrompt: Bool {
        if case .terminal = self { return false }
        return true
    }
}

/// What a routine runs on: an agent CLI, or a plain shell command.
public enum Harness: String, CaseIterable, Codable, Identifiable, Sendable {
    case claude
    case codex
    case grok
    case antigravity
    case pi
    case shell

    public var id: String { rawValue }

    /// The harnesses that run an agent CLI, as opposed to a shell command.
    public static let agents = allCases.filter(\.isAgent)

    /// The CLI's name: the agent's own, or the shell that runs a command.
    public var commandName: String { self == .shell ? "zsh" : (self == .antigravity ? "agy" : rawValue) }

    public var title: String {
        switch self {
        case .claude: return "Claude Code"
        case .codex: return "Codex"
        case .grok: return "Grok Build"
        case .antigravity: return "Antigravity"
        case .pi: return "Pi"
        case .shell: return "Shell"
        }
    }

    public var isAgent: Bool { self != .shell }

    /// Where the CLI installs itself, used until the user sets another path.
    public func defaultExecutable(home: URL = FileManager.default.homeDirectoryForCurrentUser) -> String {
        switch self {
        case .claude, .grok, .antigravity: return home.appendingPathComponent(".local/bin/\(commandName)").path
        case .codex, .pi: return "/opt/homebrew/bin/\(commandName)"
        case .shell: return "/bin/\(commandName)"
        }
    }

    public var launchMode: LaunchMode {
        switch self {
        case .claude: return .claudeStream
        case .codex: return .codexDaemon
        case .grok: return .grokACP
        case .antigravity: return .antigravityStream
        case .pi: return .piRPC
        case .shell: return .screen
        }
    }

    /// The terminal command that opens session `session`, if the harness has one
    /// in that state: the executable (nil for the harness's own) and its arguments.
    /// While an agent runs, Rota holds its session and talks to it in the chat;
    /// afterwards the terminal app resumes it. A shell session exists only while it runs.
    public func terminal(session: String, running: Bool) -> (executable: String?, arguments: [String])? {
        switch (self, running) {
        case (.claude, false): return (nil, ["--resume", session])
        case (.codex, false): return (nil, ["resume", session])
        case (.grok, false): return (nil, ["--resume", session])
        case (.antigravity, false): return (nil, ["--conversation", session])
        case (.pi, false): return (nil, ["--session", session])
        case (.shell, true): return ("/usr/bin/screen", ["-r", session])
        case (.claude, true), (.codex, true), (.grok, true), (.antigravity, true), (.pi, true), (.shell, false):
            return nil
        }
    }

    /// Whether Rota's chat field can message the session: every agent can, running
    /// or finished; a shell command takes input only in its terminal.
    public var takesMessages: Bool { launchMode.capabilities.messages != .terminal }
}
