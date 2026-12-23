import Foundation
import os

/// Stack samples of Rota itself, taken while its main thread is stalled: the performance journal
/// says how long a stall lasted, a sample says where it was. Owned by the diagnostic queue.
final class StallStacks {
    static let kept = 10
    static let cooldown: TimeInterval = 60
    private static let log = Logger(subsystem: "com.wiltodelta.rota", category: "performance")
    private let directory: URL
    private var lastCapture: TimeInterval?
    private var running: Process?

    init(directory: URL) {
        self.directory = directory
    }

    /// One sample at a time and at most one per cooldown, so a struggling Mac is not loaded further.
    func mayCapture(at now: TimeInterval) -> Bool {
        running == nil && lastCapture.map { now - $0 >= Self.cooldown } ?? true
    }

    /// Runs `sample` on this process and calls `saved` on `queue` once its report is stored.
    func capture(at now: TimeInterval, on queue: DispatchQueue, saved: @escaping @Sendable () -> Void) {
        guard mayCapture(at: now) else { return }
        lastCapture = now
        let report = FileManager.default.temporaryDirectory
            .appendingPathComponent("rota-stall-\(UUID().uuidString).txt")
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
        process.arguments = [String(ProcessInfo.processInfo.processIdentifier), "2", "10", "-file", report.path]
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        nonisolated(unsafe) let stacks = self
        process.terminationHandler = { _ in
            queue.async {
                stacks.running = nil
                defer { try? FileManager.default.removeItem(at: report) }
                do {
                    try stacks.store(String(contentsOf: report, encoding: .utf8), at: Date())
                    saved()
                } catch {
                    Self.log.error("Couldn't save a main-thread stack: \(error, privacy: .private)")
                }
            }
        }
        do {
            try process.run()
            running = process
        } catch {
            Self.log.error("Couldn't sample the main thread: \(error, privacy: .private)")
        }
    }

    /// Saves a report readable only by the user, without the home folder's name, and drops the oldest.
    func store(_ report: String, at date: Date) throws {
        let files = FileManager.default
        let stamp = ISO8601DateFormatter().string(from: date).replacingOccurrences(of: ":", with: "-")
        let text = report.replacingOccurrences(of: files.homeDirectoryForCurrentUser.path, with: "~")
        let file = directory.appendingPathComponent("stall-\(stamp).txt")
        guard files.createFile(atPath: file.path, contents: Data(text.utf8),
                               attributes: [.posixPermissions: 0o600]) else { throw CocoaError(.fileWriteUnknown) }
        let stored = try files.contentsOfDirectory(atPath: directory.path)
            .filter { $0.hasPrefix("stall-") }.sorted()
        for name in stored.dropLast(Self.kept) {
            try files.removeItem(at: directory.appendingPathComponent(name))
        }
    }
}
