@testable import Rota
import RotaCore
import XCTest

final class RoutineOrderTests: XCTestCase {
    func testNextRunsComeFirstAndUnscheduledRoutinesKeepTheirOrder() {
        let routines = [
            routine("late", next: 300),
            routine("paused", next: 10, enabled: false),
            routine("soon", next: 100),
            routine("no-date", next: nil),
            routine("same-time", next: 100),
            routine("overdue", next: -100)
        ]
        XCTAssertEqual(RoutineOrder.byNextRun(routines).map(\.id),
                       ["overdue", "soon", "same-time", "late", "paused", "no-date"])
        XCTAssertEqual(routines.first?.id, "late", "Display sorting must not reorder the stored collection")
    }

    func testChangingNextRunOrDisablingMovesTheRoutine() {
        var routines = [routine("first", next: 100), routine("second", next: 200)]
        XCTAssertEqual(RoutineOrder.byNextRun(routines).map(\.id), ["first", "second"])
        routines[0].nextFire = Date(timeIntervalSince1970: 300)
        XCTAssertEqual(RoutineOrder.byNextRun(routines).map(\.id), ["second", "first"])
        routines[1].enabled = false
        XCTAssertEqual(RoutineOrder.byNextRun(routines).map(\.id), ["first", "second"])
        XCTAssertTrue(RoutineOrder.byNextRun([]).isEmpty)
    }

    /// "Weekly" beside a Thursday start would promise Thursdays while the cron runs on Mondays.
    func testARepetitionIsNamedOnlyWhenItFollowsFromTheStartDate() throws {
        let thursday = try XCTUnwrap(Calendar.current.date(from: DateComponents(
            year: 2026, month: 12, day: 24, hour: 16, minute: 22)))
        var weekly = routine("weekly", next: nil)
        weekly.repeats = true
        weekly.schedule = "0 9 * * 1"
        XCTAssertEqual(Repetition.match(weekly), .weekly, "without a start date the cron alone decides")
        weekly.scheduledAt = thursday
        XCTAssertEqual(Repetition.match(weekly), .custom)
        weekly.schedule = "22 16 * * 4"
        XCTAssertEqual(Repetition.match(weekly), .weekly)
        for repetition in Repetition.allCases {
            guard let cron = repetition.cron(from: thursday) else { continue }
            weekly.schedule = cron
            XCTAssertEqual(Repetition.match(weekly), repetition, "a form's own choice reads back")
        }
    }

    func testNameSearchIgnoresCaseAndDiacriticsAndKeepsOrder() {
        let routines = [routine("a", name: "Daily Café report"), routine("b", name: "Backup"),
                        routine("c", name: "weekly cafe digest")]
        XCTAssertEqual(RoutineOrder.matching(routines, query: "CAFE").map(\.id), ["a", "c"])
        XCTAssertEqual(RoutineOrder.matching(routines, query: "  back ").map(\.id), ["b"])
        XCTAssertEqual(RoutineOrder.matching(routines, query: " ").map(\.id), ["a", "b", "c"])
        XCTAssertTrue(RoutineOrder.matching(routines, query: "missing").isEmpty)
        XCTAssertEqual(RoutineOrder.matching(routines, query: "b").map(\.id), ["b"],
                       "The search matches names, not ids")
    }

    private func routine(_ id: String, name: String? = nil, next: TimeInterval? = nil,
                         enabled: Bool = true) -> Routine {
        Routine(id: id, name: name ?? id, workingDirectory: "/tmp", schedule: "0 9 * * *", enabled: enabled,
                prompt: "Synthetic fixture", nextFire: next.map { Date(timeIntervalSince1970: $0) })
    }
}
