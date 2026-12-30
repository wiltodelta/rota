@testable import RotaCore
import XCTest

final class RoutineEditingTests: XCTestCase {
    private let opened = Routine(id: "report", name: "Report", workingDirectory: "/tmp", schedule: "0 9 * * *",
                                 harness: .claude, enabled: true, prompt: "Old", model: "a", effort: "low")

    func testSavingAnEditorKeepsChangesMadeWhileItWasOpen() {
        var current = opened
        current.enabled = false
        current.prompt = "Changed by an agent"
        current.runLimit = 3
        var draft = opened
        draft.name = "Renamed"

        var expected = current
        expected.name = "Renamed"
        XCTAssertEqual(current.applying(draft, since: opened), expected)
    }

    func testEditedFieldsWinAndCoupledFieldsMoveTogether() {
        var current = opened
        current.model = "b"
        current.runLimit = 3
        var draft = opened
        draft.harness = .codex
        draft.model = nil
        draft.effort = nil
        draft.schedule = "0 10 * * *"
        draft.prompt = "Mine"
        draft.workingDirectory = "/"
        draft.timeLimitMinutes = 5
        draft.quiet = true

        XCTAssertEqual(current.applying(draft, since: opened), draft)
    }
}
