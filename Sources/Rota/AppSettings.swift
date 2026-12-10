import Foundation
import RotaCore
import SwiftUI

/// User preferences kept in UserDefaults.
@MainActor
@Observable
final class AppSettings {
    private let defaults: UserDefaults

    var notifyOnSuccess: Bool {
        didSet { defaults.set(notifyOnSuccess, forKey: "notifyOnSuccess") }
    }

    private var executables: [String: String] {
        didSet { defaults.set(executables, forKey: "executables") }
    }

    /// The terminal app sessions open in; nil follows the macOS default terminal.
    var terminalApp: String? {
        didSet { defaults.set(terminalApp, forKey: "terminalApp") }
    }

    /// Claude routines run as an interactive `claude` (on by default), else as `claude -p`.
    var claudeInteractive: Bool {
        didSet { defaults.set(claudeInteractive, forKey: "claudeInteractive") }
    }

    /// Messages sent with one click from under the chat; deleted defaults stay deleted.
    var quickReplies: [QuickReply] {
        didSet { defaults.set(try? JSONEncoder().encode(quickReplies), forKey: "quickReplies") }
    }

    /// The agent a finished Shell session's field asks about its run.
    var discussionAgent: Harness {
        didSet { defaults.set(discussionAgent.rawValue, forKey: "discussionAgent") }
    }

    /// The model and reasoning effort chosen per agent for those discussions; none means its default.
    var discussionModels: [Harness: String] {
        didSet { defaults.set(Self.byName(discussionModels), forKey: "discussionModels") }
    }
    var discussionEfforts: [Harness: String] {
        didSet { defaults.set(Self.byName(discussionEfforts), forKey: "discussionEfforts") }
    }

    init(defaults: UserDefaults = .standard, refreshOnInit: Bool = true) {
        self.defaults = defaults
        notifyOnSuccess = defaults.bool(forKey: "notifyOnSuccess")
        executables = defaults.dictionary(forKey: "executables") as? [String: String] ?? [:]
        terminalApp = defaults.string(forKey: "terminalApp")
        claudeInteractive = defaults.object(forKey: "claudeInteractive") as? Bool ?? true
        quickReplies = Self.storedReplies(defaults)
        discussionAgent = defaults.string(forKey: "discussionAgent").flatMap(Harness.init(rawValue:))
            .flatMap { $0.isAgent ? $0 : nil } ?? .claude
        discussionModels = Self.byHarness(defaults.dictionary(forKey: "discussionModels"))
        discussionEfforts = Self.byHarness(defaults.dictionary(forKey: "discussionEfforts"))
        if refreshOnInit { refreshInstalled() }
    }

    /// The installed copies of each agent CLI, found at launch and when Settings open.
    private(set) var installed: [Harness: [InstalledExecutable]] = [:]
    /// The models each agent offers, read from its CLI with the copies.
    private(set) var models: [Harness: [ModelOption]] = [:]
    private(set) var loadingModels = Set<Harness>()

    /// The path runs use: the one picked in Settings, else the first installed
    /// copy, else where the CLI's installer puts it. The shell is always zsh.
    func executable(for harness: Harness) -> String {
        harness == .shell ? harness.defaultExecutable()
            : Self.resolve(harness, chosen: chosenExecutable(for: harness), installed: installed[harness] ?? [])
    }

    private nonisolated static func resolve(_ harness: Harness, chosen: String?,
                                            installed: [InstalledExecutable]) -> String {
        chosen ?? installed.first?.path ?? harness.defaultExecutable()
    }

    /// The path picked in Settings; nil means automatic.
    func chosenExecutable(for harness: Harness) -> String? {
        executables[harness.rawValue].flatMap { $0.isEmpty ? nil : $0 }
    }

    func setExecutable(_ path: String?, for harness: Harness) {
        executables[harness.rawValue] = path
    }

    @ObservationIgnored private var refreshing: Task<Void, Never>?

    /// Finds the installed copies, then each agent's models, all agents at once.
    /// Publish each catalog as it arrives; a slow CLI must not hold up another.
    /// An empty catalog is read again after each of `retryDelays`: at login the
    /// network may not be up yet, and an agent that lists models online returns none.
    /// `networkBecameAvailable` covers a network that comes back later.
    /// A newer call replaces one still running, so the latest choices win.
    @discardableResult
    func refreshInstalled(
        discover: @escaping @Sendable () -> [Harness: [InstalledExecutable]] = {
            ExecutableDiscovery.installedAgents()
        },
        catalog: @escaping @Sendable (Harness, String) async -> [ModelOption] = {
            ModelCatalog.models(for: $0, executable: $1)
        },
        retryDelays: [Duration] = [.seconds(20), .seconds(60), .seconds(300)]
    ) -> Task<Void, Never> {
        let chosen = Dictionary(uniqueKeysWithValues: Harness.agents.map { ($0, chosenExecutable(for: $0)) })
        refreshing?.cancel()
        loadingModels = Set(Harness.agents)
        let refresh = Task.detached(priority: .utility) {
            let found = discover()
            guard !Task.isCancelled else { return }
            await MainActor.run {
                guard !Task.isCancelled else { return }
                self.installed = found
            }
            await withTaskGroup(of: Void.self) { group in
                for harness in Harness.agents {
                    let executable = Self.resolve(harness, chosen: chosen[harness] ?? nil,
                                                  installed: found[harness] ?? [])
                    group.addTask {
                        for delay in [.zero] + retryDelays {
                            try? await Task.sleep(for: delay)
                            guard !Task.isCancelled else { return }
                            let options = await catalog(harness, executable)
                            await MainActor.run {
                                guard !Task.isCancelled else { return }
                                if self.models[harness] != options { self.models[harness] = options }
                                self.loadingModels.remove(harness)
                            }
                            if !options.isEmpty { return }
                        }
                    }
                }
            }
        }
        refreshing = refresh
        return refresh
    }

    /// Reads the catalogs again when an installed agent listed no models: it may
    /// have been offline. Returns nil when every installed agent has its models.
    @discardableResult
    func networkBecameAvailable(
        refresh: (AppSettings) -> Task<Void, Never> = { $0.refreshInstalled() }
    ) -> Task<Void, Never>? {
        let empty = Harness.agents.contains { harness in
            models[harness]?.isEmpty == true && !loadingModels.contains(harness)
                && (chosenExecutable(for: harness) != nil || !(installed[harness] ?? []).isEmpty)
        }
        return empty ? refresh(self) : nil
    }

    private static func byName(_ values: [Harness: String]) -> [String: String] {
        Dictionary(uniqueKeysWithValues: values.map { ($0.key.rawValue, $0.value) })
    }

    private static func byHarness(_ stored: [String: Any]?) -> [Harness: String] {
        var values: [Harness: String] = [:]
        for (name, value) in stored ?? [:] {
            if let harness = Harness(rawValue: name), harness.isAgent, let value = value as? String {
                values[harness] = value
            }
        }
        return values
    }
}
