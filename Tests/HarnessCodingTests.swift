@testable import RotaCore
import XCTest

/// Swift decodes the launch modes and harnesses Rust writes into run records.
final class HarnessCodingTests: XCTestCase {
    func testPiDecodesFromRustEncoding() throws {
        let mode = try JSONDecoder().decode(LaunchMode.self, from: Data(#"{"piRPC":{}}"#.utf8))
        XCTAssertEqual(mode, .piRPC)
        XCTAssertEqual(mode.name, "piRPC")
        XCTAssertEqual(mode.capabilities.messages, .steer)
        XCTAssertEqual(mode.capabilities.questions, .hosted)
        XCTAssertEqual(Harness(rawValue: "pi")?.launchMode, .piRPC)
        XCTAssertTrue(Harness.agents.contains(.pi))
        XCTAssertEqual(Harness.pi.terminal(session: "s1", running: false)?.arguments, ["--session", "s1"])
    }
}
