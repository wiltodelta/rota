import Foundation

public struct Routine: Codable, Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var workingDirectory: String
    public var schedule: String
    /// A one-time date, or the earliest date for a repeating schedule.
    public var scheduledAt: Date?
    public var repeats: Bool
    public var runLimit: Int?
    /// Scheduled attempts only; manual runs and skipped slots do not count.
    public var scheduledRunCount: Int
    public var scheduleCompletedAt: Date?
    public var harness: Harness
    public var enabled: Bool
    public var prompt: String
    /// Stops a run that takes longer; nil lets every run take as long as it needs.
    public var timeLimitMinutes: Int?
    /// A successful run posts no notification and is filed as read; failures still notify.
    public var quiet: Bool = false
    /// The model id to run on; nil leaves the harness's own default.
    public var model: String?
    /// The reasoning effort; nil leaves the model's default.
    public var effort: String?
    /// The next slot the scheduler will fire; nil while disabled.
    public var nextFire: Date?
    /// Stable source identity, independent of the editable display name and local id.
    public var importIdentity: String?

    public init(id: String, name: String, workingDirectory: String, schedule: String,
                harness: Harness = .claude, enabled: Bool = false, prompt: String,
                timeLimitMinutes: Int? = nil, nextFire: Date? = nil, model: String? = nil, effort: String? = nil,
                scheduledAt: Date? = nil, repeats: Bool = true, runLimit: Int? = nil) {
        self.id = id
        self.name = name
        self.workingDirectory = workingDirectory
        self.schedule = schedule
        self.scheduledAt = scheduledAt
        self.repeats = repeats
        self.runLimit = runLimit
        self.scheduledRunCount = 0
        self.harness = harness
        self.enabled = enabled
        self.prompt = prompt
        self.timeLimitMinutes = timeLimitMinutes
        self.nextFire = nextFire
        self.model = model
        self.effort = effort
    }

    /// 0.1 saved `timeoutMinutes`, 60 unless changed. Its 60 was a default
    /// nobody chose, so it loads as no limit; any other value was picked and stays.
    private enum LegacyKeys: String, CodingKey { case timeoutMinutes }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        name = try values.decode(String.self, forKey: .name)
        workingDirectory = try values.decode(String.self, forKey: .workingDirectory)
        schedule = try values.decode(String.self, forKey: .schedule)
        scheduledAt = try values.decodeIfPresent(Date.self, forKey: .scheduledAt)
        repeats = try values.decodeIfPresent(Bool.self, forKey: .repeats) ?? true
        runLimit = try values.decodeIfPresent(Int.self, forKey: .runLimit)
        scheduledRunCount = try values.decodeIfPresent(Int.self, forKey: .scheduledRunCount) ?? 0
        scheduleCompletedAt = try values.decodeIfPresent(Date.self, forKey: .scheduleCompletedAt)
        guard scheduledRunCount >= 0 else {
            throw DecodingError.dataCorruptedError(forKey: .scheduledRunCount, in: values,
                                                  debugDescription: "Scheduled run count cannot be negative.")
        }
        harness = try values.decode(Harness.self, forKey: .harness)
        enabled = try values.decode(Bool.self, forKey: .enabled)
        prompt = try values.decode(String.self, forKey: .prompt)
        nextFire = try values.decodeIfPresent(Date.self, forKey: .nextFire)
        importIdentity = try values.decodeIfPresent(String.self, forKey: .importIdentity)
        model = try values.decodeIfPresent(String.self, forKey: .model)
        effort = try values.decodeIfPresent(String.self, forKey: .effort)
        let legacy = try decoder.container(keyedBy: LegacyKeys.self)
            .decodeIfPresent(Int.self, forKey: .timeoutMinutes)
        timeLimitMinutes = try values.decodeIfPresent(Int.self, forKey: .timeLimitMinutes)
            ?? legacy.flatMap { $0 == 60 ? nil : $0 }
        quiet = try values.decodeIfPresent(Bool.self, forKey: .quiet) ?? false
    }

    /// The handoff Claude Desktop stubs carry, for a routine created by hand.
    public static func defaultPrompt(skill: String, workingDirectory: String) -> String {
        """
        Invoke the `\(skill)` skill from this session's working directory, \
        `\(workingDirectory)`, and follow it exactly. Its canonical body is \
        `.claude/skills/\(skill)/SKILL.md` in the repository; read it there.
        """
    }

    /// This routine with what `draft` changed since `opened`, so saving an editor keeps a pause or
    /// an edit made elsewhere while it was open. The agent's fields move together, as do the schedule's.
    public func applying(_ draft: Routine, since opened: Routine) -> Routine {
        var merged = self
        func take<Value: Equatable>(_ field: WritableKeyPath<Routine, Value>) {
            if draft[keyPath: field] != opened[keyPath: field] { merged[keyPath: field] = draft[keyPath: field] }
        }
        take(\.name)
        take(\.workingDirectory)
        take(\.prompt)
        take(\.timeLimitMinutes)
        take(\.quiet)
        if (draft.harness, draft.model, draft.effort) != (opened.harness, opened.model, opened.effort) {
            (merged.harness, merged.model, merged.effort) = (draft.harness, draft.model, draft.effort)
        }
        if (draft.schedule, draft.scheduledAt, draft.repeats, draft.runLimit)
            != (opened.schedule, opened.scheduledAt, opened.repeats, opened.runLimit) {
            (merged.schedule, merged.scheduledAt) = (draft.schedule, draft.scheduledAt)
            (merged.repeats, merged.runLimit) = (draft.repeats, draft.runLimit)
        }
        return merged
    }

    /// Lowercase letters, digits, - and _: an id names a file and a skill folder.
    public static func isValidID(_ id: String) -> Bool {
        let allowed = CharacterSet.lowercaseLetters.union(.decimalDigits).union(CharacterSet(charactersIn: "-_"))
        return !id.isEmpty && id.unicodeScalars.allSatisfy { $0.isASCII && allowed.contains($0) }
    }

    /// Why the routine cannot be saved, or nil. The window, the `rota` command
    /// and the MCP tools share it; `checkingID` is off for an existing routine,
    /// which keeps the id it was imported with.
    public func problem(checkingID: Bool = true, now: Date = .now) -> String? {
        if checkingID, id.isEmpty { return "Give the routine an id, such as weekly-report." }
        if checkingID, !Self.isValidID(id) {
            return "An id is lowercase letters, digits, - and _, such as weekly-report."
        }
        var isFolder: ObjCBool = false
        guard FileManager.default.fileExists(atPath: workingDirectory, isDirectory: &isFolder), isFolder.boolValue
        else {
            return workingDirectory.isEmpty ? "Choose the project folder."
                : "The project folder \(workingDirectory) does not exist."
        }
        if let problem = scheduleProblem(now: now) { return problem }
        guard !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return harness.isAgent ? "Give a prompt or a skill." : "Give the command."
        }
        if let limit = timeLimitMinutes, !(1...1440).contains(limit) {
            return "A time limit is 1 to 1440 minutes, or none."
        }
        return nil
    }
}
