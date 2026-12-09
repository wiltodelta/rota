import SwiftUI

extension AppModel {
    /// Edit > Find Routine: shows the sidebar and puts the cursor in its search.
    func findRoutine() {
        guard !scheduler.routines.isEmpty else { return }
        closeSettings()
        sidebarVisible = true
        showMainWindow()
        keyboard.focusRoutineSearch()
    }
}

/// Narrows the sidebar's routines by name. Return or Down opens the first match;
/// Escape clears the search, then returns to the list.
struct RoutineSearchField: View {
    @Environment(\.interfaceScale) private var metrics
    @Binding var query: String
    let openFirstMatch: () -> Void
    let leave: () -> Void

    var body: some View {
        HStack(spacing: metrics.points(6)) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Color.secondaryText)
                .accessibilityHidden(true)
            TextField("Search routines", text: $query)
                .textFieldStyle(.plain)
                .interfaceFont(.body)
                .onSubmit(openFirstMatch)
                .onKeyPress(.downArrow) {
                    openFirstMatch()
                    return .handled
                }
                .onExitCommand {
                    if query.isEmpty { leave() } else { query = "" }
                }
                .accessibilityLabel("Search Routines")
                .accessibilityIdentifier("routineSearch")
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Color.secondaryText)
                }
                .buttonStyle(.plain)
                .help("Clear search")
                .accessibilityLabel("Clear Search")
                .accessibilityIdentifier("clearRoutineSearch")
            }
        }
        .padding(.horizontal, metrics.points(8))
        .frame(minHeight: metrics.points(28))
        .modifier(ControlSurface(shape: Capsule()))
    }
}
