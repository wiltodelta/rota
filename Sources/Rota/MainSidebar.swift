import AppKit
import RotaCore
import SwiftUI

struct MainSidebar: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(\.appearsActive) private var appearsActive
    @Environment(AppModel.self) private var model
    private enum Focus: Hashable { case list, filter, search }
    @FocusState private var focus: Focus?
    @State private var filterFocusRequested = false
    @State private var routineToDelete: Routine?
    /// Where the native Routines header and the session rows' content start. Sessions and
    /// the day titles are list rows, whose inset the system sets wider than a header's.
    @State private var headerEdge: CGFloat?
    @State private var rowEdge: CGFloat?
    @State private var rowHeights = SidebarRowHeights()

    let records: [RunRecord]

    var body: some View {
        @Bindable var model = model
        let visible = model.sessionFilter.visibleRecords(records, selection: model.selection)
        // The filter button sits in the list, so AppKit keeps the accent selection under it too.
        let activeList = appearsActive && (focus == .list || focus == .filter)
        ScrollViewReader { proxy in
            List(selection: $model.selection) {
                // Its own view: typing in the search redraws only the routines.
                RoutinesSection(activeList: activeList, headerEdge: $headerEdge)
                Section {
                    sessionHeader
                        .selectionDisabled()
                        .id("sessionFilterHeader")
                    if !model.sessionFilter.selected.isEmpty {
                        SessionFilterFlow(spacing: metrics.points(8)) {
                            ForEach(model.sessionFilter.selected) { filter in
                                SessionFilterToken(filter: filter)
                            }
                        }
                        .selectionDisabled()
                    }
                    if visible.isEmpty {
                        Text(records.isEmpty ? "No sessions yet" : "No matching sessions")
                            .interfaceFont(.callout)
                            .foregroundStyle(Color.secondaryText)
                            .selectionDisabled()
                            .accessibilityIdentifier("sessionFilterEmpty")
                    }
                    ForEach(SessionGroup.group(visible), id: \.title) { group in
                        Text(group.title)
                            .interfaceFont(.caption)
                            .foregroundStyle(Color.secondaryText)
                            .padding(.leading, headingShift)
                            .accessibilityAddTraits(.isHeader)
                            .selectionDisabled()
                        ForEach(group.records) { record in
                            SessionRow(record: record,
                                       onAccent: activeList && model.selection == .session(record.id))
                                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in
                                    rowHeights.changed()
                                }
                                .interfaceFont(.body).tag(SidebarItem.session(record.id))
                        }
                    }
                }
            }
            .accessibilityIdentifier("routineSidebar")
            .focused($focus, equals: .list)
            .background(SidebarSelectionScroller(selection: model.selection, suppress: focus == .filter,
                                                 rowHeights: rowHeights))
            .onKeyPress(keys: [.tab, KeyEquivalent("\u{19}")]) { press in
                // Shift-Tab from the filter bubbles up here too; it continues to the previous control.
                guard focus == .list, press.modifiers.contains(.shift) || press.key.character == "\u{19}" else {
                    return .ignored
                }
                proxy.scrollTo("sessionFilterHeader", anchor: .top)
                filterFocusRequested = true
                return .handled
            }
            // As in Mail: Return goes to the message, Space and Page keys read it, Delete removes it.
            .onKeyPress(.return) {
                guard focus == .list, case .session = model.selection else { return .ignored }
                model.keyboard.focusComposer()
                return .handled
            }
            .onKeyPress(keys: [.space, .pageUp, .pageDown]) { press in
                guard focus == .list, case .session = model.selection else { return .ignored }
                model.keyboard.scrollTranscript(down: press.key == .pageDown
                                                    || (press.key == .space && !press.modifiers.contains(.shift)))
                return .handled
            }
            .onDeleteCommand {
                guard focus == .list else { return }
                switch model.selection {
                case .session(let id):
                    if let record = model.scheduler.current(id), model.scheduler.canDelete(record) {
                        model.sessionToDelete = record
                    }
                case .routine(let id): routineToDelete = model.scheduler.routine(id)
                case .calendar, nil: break
                }
            }
            .onChange(of: model.keyboard.listFocus) { focus = .list }
            .routineDeleteConfirmation($routineToDelete)
            // Outside the list's focus and key handlers, so typing never reaches them.
            .safeAreaInset(edge: .top, spacing: 0) {
                if !model.scheduler.routines.isEmpty { searchField }
            }
        }
    }

    private var searchField: some View {
        @Bindable var model = model
        return RoutineSearchField(query: $model.routineSearch, openFirstMatch: openFirstMatch,
                                  leave: { focus = .list })
            .focused($focus, equals: .search)
            .padding(.horizontal, metrics.points(10))
            .padding(.vertical, metrics.points(6))
            .onChange(of: model.keyboard.routineSearchFocus) { focus = .search }
    }

    /// Return or Down in the search opens the first match, then moves on through the list.
    private func openFirstMatch() {
        let routines = RoutineOrder.byNextRun(model.scheduler.routines)
        guard let first = RoutineOrder.matching(routines, query: model.routineSearch).first else { return }
        model.selection = .routine(first.id)
        focus = .list
    }

    /// Moves a heading in a list row onto the Routines header's edge, whatever insets
    /// this macOS version and interface scale give each.
    private var headingShift: CGFloat {
        guard let headerEdge, let rowEdge else { return 0 }
        return headerEdge - rowEdge
    }

    private var sessionHeader: some View {
        HStack(spacing: metrics.points(8)) {
            SidebarHeader(title: "Sessions").padding(.leading, headingShift)
            Spacer(minLength: 0)
            SessionFilterMenu(filter: model.sessionFilter) { focus = .list }
                .focused($focus, equals: .filter)
                .task(id: filterFocusRequested) {
                    guard filterFocusRequested else { return }
                    focus = .filter
                    filterFocusRequested = false
                }
                .onKeyPress(keys: [.tab]) { press in
                    guard !press.modifiers.contains(.shift) else { return .ignored }
                    focus = .list
                    return .handled
                }
        }
        .textCase(nil)
        .leadingEdge($rowEdge)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sessionsSection")
    }
}

/// The Routines section, narrowed by the sidebar's name search; a search shows its
/// matches even when the section is collapsed.
private struct RoutinesSection: View {
    @Environment(AppModel.self) private var model
    @AppStorage("routinesExpanded") private var routinesExpanded = true
    let activeList: Bool
    @Binding var headerEdge: CGFloat?

    var body: some View {
        let routines = RoutineOrder.matching(RoutineOrder.byNextRun(model.scheduler.routines),
                                             query: model.routineSearch)
        let searching = RoutineOrder.isSearching(model.routineSearch)
        Section(isExpanded: Binding(get: { routinesExpanded || searching }, set: { routinesExpanded = $0 })) {
            ForEach(routines) { routine in
                RoutineRow(routine: routine, onAccent: activeList && model.selection == .routine(routine.id))
                    .interfaceFont(.body)
                    .tag(SidebarItem.routine(routine.id))
            }
            if routines.isEmpty {
                Text(searching ? "No matching routines" : "No routines yet")
                    .interfaceFont(.callout)
                    .foregroundStyle(Color.secondaryText)
                    .selectionDisabled()
                    .accessibilityIdentifier("routineSearchEmpty")
            }
        } header: {
            SidebarHeader(title: "Routines")
                .leadingEdge($headerEdge)
        }
    }
}

/// A routine in the sidebar: its name, and its agent with the next run.
private struct RoutineRow: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let routine: Routine
    /// Selected in the focused list; passed in, so only the rows whose value flips redraw.
    let onAccent: Bool

    var body: some View {
        HStack(spacing: metrics.points(SidebarIconColumn.gap)) {
            HarnessStatusIcon(harness: routine.harness, foreground: SidebarText.primary(onAccent: onAccent)) {
                StatusDot(routine: routine)
            }
            VStack(alignment: .leading, spacing: metrics.points(1)) {
                // Explicit, so an inactive window does not dim the name below its caption.
                Text(routine.name).interfaceFont(.body)
                    .lineLimit(1).foregroundStyle(SidebarText.primary(onAccent: onAccent))
                TimelineView(.periodic(from: .now, by: 30)) { _ in
                    Text(NextRunFormat.subtitle(routine, running: model.scheduler.hasActiveSession(routine.id)))
                        .interfaceFont(.caption)
                        .foregroundStyle(SidebarText.caption(onAccent: onAccent))
                        .lineLimit(2)
                        .accessibilityIdentifier("routineHarness-" + routine.id)
                }
            }
        }
    }
}

private struct SessionRow: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let record: RunRecord
    /// Selected in the focused list, as for `RoutineRow`.
    let onAccent: Bool

    var body: some View {
        HStack(spacing: metrics.points(SidebarIconColumn.gap)) {
            HarnessStatusIcon(harness: record.harness, foreground: SidebarText.primary(onAccent: onAccent)) {
                Group {
                    if record.isReconnecting || (record.outcome == .running && record.terminalState != .waiting) {
                        RunActivityIndicator()
                    } else {
                        StatusMark(color: color, failed: record.showsFailure)
                    }
                }
                .accessibilityElement()
                .accessibilityLabel(record.statusTitle)
            }
            VStack(alignment: .leading, spacing: metrics.points(1)) {
                SessionPreviewText(record: record)
                    .interfaceFont(.body)
                    .fontWeight(record.isUnread ? .semibold : .regular)
                    // Explicit, so an inactive window does not dim the preview below its captions.
                    .foregroundStyle(SidebarText.primary(onAccent: onAccent))
                    .lineLimit(2)
                    .accessibilityIdentifier("sidebarPreview-" + record.id.uuidString)
                Text(model.scheduler.routine(record.routineID)?.name ?? record.routineID)
                    .interfaceFont(.caption)
                    .foregroundStyle(SidebarText.caption(onAccent: onAccent))
                    .lineLimit(1)
                Text(details)
                    .interfaceFont(.caption)
                    .foregroundStyle(SidebarText.caption(onAccent: onAccent))
                    .lineLimit(1)
                    .accessibilityIdentifier("sessionHarness-" + record.id.uuidString)
            }
            Spacer(minLength: 0)
            if record.attention != nil {
                Image(systemName: "exclamationmark.bubble.fill")
                    .foregroundStyle(onAccent ? SidebarText.primary(onAccent: true) : Color.orange)
                    .help(model.scheduler.canMessage(record) ? "Needs your reply" : "Needs your attention")
                    .accessibilityLabel(model.scheduler.canMessage(record)
                        ? "Needs your reply" : "Needs your attention")
            } else if record.isUnread {
                dot(.accentColor, size: 7)
                    .accessibilityLabel("Unread")
            }
        }
        .contextMenu {
            PinButton(model: model, record: record)
            ReadMarkButton(model: model, record: record)
            Divider()
            Button("Delete Session…", role: .destructive) { model.sessionToDelete = record }
                .disabled(!model.scheduler.canDelete(record))
        }
    }

    private func dot(_ fill: Color, size: CGFloat) -> some View {
        Circle()
            .fill(fill)
            // The selected row's accent fill hides a blue or green dot.
            .overlay {
                if onAccent { Circle().strokeBorder(SidebarText.primary(onAccent: true), lineWidth: 1.5) }
            }
            .frame(width: metrics.points(size), height: metrics.points(size))
    }

    private var details: String {
        // A pinned session has no day heading above it to say when an earlier time was.
        let time: Date.FormatStyle = record.isPinned && !Calendar.current.isDateInToday(record.lastActivityAt)
            ? .dateTime.month(.abbreviated).day().hour().minute() : .dateTime.hour().minute()
        var parts = [record.harness.title, record.lastActivityAt.formatted(time), record.statusTitle]
        if record.trigger == .catchUp { parts.insert(RunRecord.lateTitle, at: 1) }
        return parts.joined(separator: " \u{00B7} ")
    }

    private var color: Color {
        if record.outcome == .running { return .blue }
        if record.awaitsReply { return .orange }
        if record.outcome == .cancelled { return Color.secondary }
        return record.showsFailure ? .red : .green
    }
}

extension View {
    /// Asks before deleting a routine with its sessions, from the sidebar or its edit sheet.
    func routineDeleteConfirmation(_ routine: Binding<Routine?>) -> some View {
        modifier(RoutineDeleteConfirmation(routine: routine))
    }
}

private struct RoutineDeleteConfirmation: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var routine: Routine?

    func body(content: Content) -> some View {
        content.confirmationDialog("Delete \(routine?.name ?? "Routine")?", isPresented: Binding(
            get: { routine != nil }, set: { if !$0 { routine = nil } }
        ), presenting: routine) { routine in
            Button("Delete Routine", role: .destructive) {
                // Leave the routine first, so the window never shows one that is gone.
                let shown = model.selection
                model.selection = nil
                // Its settings sheet too, which would cover the reason a deletion was refused.
                model.editingRoutineID = nil
                let deletion = model.scheduler.delete(routine.id)
                Task {
                    if await !deletion.value, model.selection == nil { model.selection = shown }
                }
            }
            .accessibilityIdentifier("confirmDeleteRoutine")
        } message: { routine in
            // A Shell routine runs a command and has no skill.
            Text("Its sessions and logs are deleted too."
                 + (routine.harness.isAgent ? " The project skill is not touched." : ""))
        }
    }
}

extension AppModel {
    func showMainWindow(selecting item: SidebarItem? = nil) {
        if let item { selection = item }
        openMainWindow()
    }

    func selectSessionFilter(_ filter: SessionFilter) {
        sessionFilter = SessionFilters(filter)
        selection = sessionFilter.destination(from: selection, records: scheduler.allRecords())
    }
    func toggleSessionFilter(_ filter: SessionFilter) {
        sessionFilter = sessionFilter.toggling(filter)
        selection = sessionFilter.destination(from: selection, records: scheduler.allRecords())
    }

    /// A routine's latest session, or the routine itself before its first run.
    func latest(of routineID: String) -> SidebarItem {
        SidebarItem.latest(routineID: routineID, records: scheduler.records(for: routineID))
    }
}

private extension View {
    /// Reports where this view starts, so two rows of one list can share an edge.
    func leadingEdge(_ edge: Binding<CGFloat?>) -> some View {
        onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minX } action: { edge.wrappedValue = $0 }
    }
}
