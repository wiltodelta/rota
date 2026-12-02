internal import CRotaFFI
import Foundation

public struct ControlError: Error, Equatable, LocalizedError, Sendable {
    public var message: String

    public init(_ message: String) {
        self.message = message
    }

    public var errorDescription: String? { message }
}

/// Unix domain socket control server served by `rota-core`'s `ControlServer` straight from the
/// scheduler: requests from the `rota` command and MCP run on Rust's threads and never touch the
/// main actor. Guards its handle with an internal lock and is `@unchecked Sendable`.
public final class ControlServer: @unchecked Sendable {
    public static var standardSocket: URL {
        StorageLocation.standard.root.appendingPathComponent("rota.sock")
    }

    private let socketURL: URL
    private let scheduler: Scheduler
    private let lock = NSLock()
    private var handle: OpaquePointer?

    public init(socket: URL = ControlServer.standardSocket, scheduler: Scheduler) {
        self.socketURL = socket
        self.scheduler = scheduler
    }

    public func start() throws {
        lock.lock()
        defer { lock.unlock() }
        guard handle == nil else { return }
        guard let schedulerHandle = scheduler.handle else {
            throw ControlError("Scheduler is unavailable.")
        }
        var errPtr: UnsafeMutablePointer<CChar>?
        let created = socketURL.path.withCString { sockPtr in
            rota_control_server_start(schedulerHandle, sockPtr, &errPtr)
        }
        guard let created else {
            let message = FFIJSON.string(taking: errPtr) ?? "Could not start control server."
            throw ControlError(message)
        }
        handle = created
    }

    public func stop() {
        lock.lock()
        let current = handle
        handle = nil
        lock.unlock()
        if let current {
            rota_control_server_free(current)
        }
    }

    deinit {
        stop()
    }
}

public enum ControlCLI {
    public struct Arguments: Sendable {
        public let raw: [String]

        public init(_ raw: [String]) {
            self.raw = raw
        }
    }

    public static func request(_ command: String, _ arguments: Arguments) throws -> (String, [String: Any]) {
        do {
            let val = try FFIBridge.callCoreRaw("control.cliRequest", params: [
                "command": command,
                "arguments": arguments.raw
            ])
            guard let dict = val as? [String: Any],
                  let method = dict["method"] as? String else {
                throw ControlError("Invalid CLI request response.")
            }
            let params = dict["params"] as? [String: Any] ?? [:]
            return (method, params)
        } catch let err as FFICallError {
            throw ControlError(err.message)
        }
    }
}

public enum ControlClient {
    public static func call(
        _ method: String,
        _ params: [String: Any] = [:],
        socket: URL = ControlServer.standardSocket,
        timeout: TimeInterval = 5
    ) throws -> Any {
        do {
            return try FFIBridge.callCoreRaw("control.clientCall", params: [
                "method": method,
                "params": params,
                "socket": socket.path,
                "timeoutSecs": timeout
            ])
        } catch let err as FFICallError {
            throw ControlError(err.message)
        }
    }
}
