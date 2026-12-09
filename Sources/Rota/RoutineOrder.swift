import Foundation
import RotaCore

/// Shared display order for the sidebar and menu bar panel, and the sidebar's name search.
enum RoutineOrder {
    static func byNextRun(_ routines: [Routine]) -> [Routine] {
        routines.sorted { lhs, rhs in
            let left = lhs.enabled ? lhs.nextFire : nil
            let right = rhs.enabled ? rhs.nextFire : nil
            switch (left, right) {
            case let (left?, right?): return left < right
            case (_?, nil): return true
            default: return false
            }
        }
    }

    /// Whether a search query narrows anything; spaces alone do not.
    static func isSearching(_ query: String) -> Bool {
        !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Routines whose name contains the query, as Finder matches: ignoring case and diacritics.
    /// A blank query keeps every routine.
    static func matching(_ routines: [Routine], query: String) -> [Routine] {
        guard isSearching(query) else { return routines }
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return routines.filter { $0.name.localizedStandardContains(query) }
    }
}
