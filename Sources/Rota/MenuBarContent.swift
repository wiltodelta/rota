import AppKit
import RotaCore
import SwiftUI

struct MenuBarContent: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    /// The row under the pointer or chosen with Up and Down, as in a menu.
    @State private var highlighted: String?
    @FocusState private var keyboardFocused: Bool

    private var routines: [Routine] {
        RoutineOrder.byNextRun(model.scheduler.routines)
    }

    private var highlightedRoutine: Routine? {
        highlighted.flatMap { id in routines.first { $0.id == id } }
    }

    private func hover(_ inside: Bool, _ routine: Routine) {
        if inside { highlighted = routine.id } else if highlighted == routine.id { highlighted = nil }
    }

    private func open(_ routine: Routine) {
        model.showMainWindow(selecting: model.latest(of: routine.id))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if routines.isEmpty {
                VStack(spacing: metrics.points(10)) {
                    Text("No routines yet").foregroundStyle(Color.secondaryText)
                    Button(interfaceTitle: "New Routine\u{2026}") {
                        model.showMainWindow()
                        model.presentingNew = true
                    }
                    .accessibilityIdentifier("panelNewRoutine")
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, metrics.points(20))
            } else {
                // Rows at their own height; a ScrollView only once they would not
                // fit, because one is greedy and stretched the panel to its limit.
                let rows = VStack(spacing: metrics.points(2)) {
                    ForEach(routines) { routine in
                        MenuRoutineRow(routine: routine, isHighlighted: highlighted == routine.id,
                                       hover: { hover($0, routine) }, open: { open(routine) })
                            .id(routine.id)
                    }
                }
                .padding(metrics.points(6))
                if routines.count > 9 {
                    ScrollViewReader { proxy in
                        ScrollView { rows }.frame(height: metrics.points(420))
                            .onChange(of: highlighted) { _, id in if let id { proxy.scrollTo(id) } }
                    }
                } else {
                    rows
                }
            }
            let records = model.scheduler.allRecords()
            let waiting = records.filter { $0.attention != nil }
            if let newest = waiting.first {
                Divider()
                Button {
                    model.showMainWindow(selecting: .session(newest.id))
                } label: {
                    let repliesOnly = waiting.allSatisfy { model.scheduler.canMessage($0) }
                    let count = waiting.count == 1 ? "1 session needs" : "\(waiting.count) sessions need"
                    // Orange marks it; the text stays primary, since orange text is unreadable on light glass.
                    Label {
                        Text("\(count) your \(repliesOnly ? "reply" : "attention")")
                            .fontWeight(.medium)
                            .foregroundStyle(Color.primary)
                    } icon: {
                        Image(systemName: "exclamationmark.bubble.fill").foregroundStyle(.orange)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.borderless)
                .padding(metrics.points(10))
                .help("Open the newest session waiting for you")
                .accessibilityIdentifier("panelNeedsReply")
            }
            let unread = records.filter(\.isUnread)
            if let newest = unread.first {
                Divider()
                Button {
                    model.showMainWindow(selecting: .session(newest.id))
                } label: {
                    Label(unread.count == 1 ? "1 unread session" : "\(unread.count) unread sessions",
                          systemImage: "tray.full")
                        .foregroundStyle(Color.primary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.borderless)
                .padding(metrics.points(10))
                .help("Open the newest unread session")
            }
            if let version = Updater.shared.pendingVersion {
                Divider()
                Button { Updater.shared.checkForUpdates() } label: {
                    HStack {
                        Label("Install Update\u{2026}", systemImage: "arrow.down.circle")
                            .foregroundStyle(Color.primary)
                        Spacer()
                        Text("Version \(version) is available").foregroundStyle(Color.secondaryText)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .padding(metrics.points(10))
            }
            Divider()
            ViewThatFits(in: .horizontal) {
                HStack(spacing: metrics.points(16)) {
                    openButton
                    Spacer()
                    settingsButton
                    quitButton
                }
                VStack(alignment: .leading, spacing: metrics.points(4)) {
                    openButton
                    HStack {
                        settingsButton
                        Spacer()
                        quitButton
                    }
                }
            }
            .buttonStyle(.plain)
            // Primary, as menu items are: secondary gray made the actions read as captions.
            .foregroundStyle(Color.primary)
            .interfaceFont(.callout)
            .padding(.horizontal, metrics.points(10))
            .padding(.vertical, metrics.points(4))
        }
        .frame(width: 340)
        .focusable()
        .focusEffectDisabled()
        .focused($keyboardFocused)
        .onKeyPress(keys: [.upArrow, .downArrow]) { press in
            highlighted = PanelHighlight.moved(highlighted, down: press.key == .downArrow, in: routines.map(\.id))
            return .handled
        }
        .onKeyPress(.return) {
            guard let routine = highlightedRoutine else { return .ignored }
            open(routine)
            return .handled
        }
        .background { runShortcuts }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
            // Each opening starts unhighlighted, with the keyboard on the routines.
            guard note.object is MenuBarPanelWindow else { return }
            highlighted = nil
            keyboardFocused = true
        }
        // One light backing preserves caption contrast while letting glass sample the backdrop.
        .background(Color(nsColor: .windowBackgroundColor).opacity(0.75))
        .environment(\.appearsActive, true)
    }

    /// Command-R and Command-. act on the highlighted row. The panel claims both
    /// keys, so the main menu's Run Now never runs the main window's routine instead.
    private var runShortcuts: some View {
        ZStack {
            Button("Run Now") {
                guard let routine = highlightedRoutine, !model.scheduler.hasActiveSession(routine.id) else { return }
                model.scheduler.run(routine, trigger: .manual)
            }
            .keyboardShortcut("r")
            Button("Stop") { highlightedRoutine.map { model.scheduler.stop($0.id) } }
                .keyboardShortcut(".")
        }
        .opacity(0)
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }

    private var openButton: some View {
        Button { model.showMainWindow() } label: {
            Text("Open Rota").fixedSize().footerTarget()
        }
    }

    private var settingsButton: some View {
        Button { model.showSettings() } label: {
            // Text only, like its neighbors: one icon among three read as a different kind of action.
            Text("Settings\u{2026}").fixedSize().footerTarget()
        }
    }

    private var quitButton: some View {
        Button { NSApp.terminate(nil) } label: { Text("Quit").fixedSize().footerTarget() }
            .help("Quit Rota")
    }
}

private struct MenuRoutineRow: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let routine: Routine
    let isHighlighted: Bool
    let hover: (Bool) -> Void
    let open: () -> Void

    var body: some View {
        let running = model.scheduler.hasActiveSession(routine.id)
        let toggleRun = {
            if running {
                model.scheduler.stop(routine.id)
            } else {
                model.scheduler.run(routine, trigger: .manual)
            }
        }
        HStack(spacing: metrics.points(SidebarIconColumn.gap)) {
            HarnessStatusIcon(harness: routine.harness) {
                StatusDot(routine: routine)
            }
            VStack(alignment: .leading, spacing: metrics.points(1)) {
                Text(routine.name).lineLimit(1)
                // The panel's view outlives each opening, so "in 3 hours" needs its own refresh.
                TimelineView(.periodic(from: .now, by: 30)) { _ in
                    Text(NextRunFormat.subtitle(routine, running: running))
                        .interfaceFont(.caption)
                        .foregroundStyle(Color.secondaryText)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            if isHighlighted {
                Button(action: toggleRun) {
                    Image(systemName: running ? "stop.fill" : "play.fill")
                }
                .buttonStyle(.borderless)
                .help(running ? "Stop (Command-.)" : "Run now (Command-R)")
            }
        }
        .padding(.horizontal, metrics.points(8))
        .padding(.vertical, metrics.points(5))
        .background(isHighlighted ? Color.primary.opacity(0.08) : .clear,
                    in: RoundedRectangle(cornerRadius: metrics.points(6)))
        .contentShape(Rectangle())
        .onHover(perform: hover)
        .onTapGesture(perform: open)
        // Hover or Up and Down show Run and Stop; VoiceOver and Full Keyboard Access get them as actions.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(routine.name)
        .accessibilityValue(spokenState(running: running))
        .accessibilityAddTraits(.isButton)
        .accessibilityHint("Opens its latest session")
        .accessibilityAction(.default, open)
        .accessibilityAction(named: running ? "Stop" : "Run Now", toggleRun)
    }

    /// The subtitle and the dot's state, the state once when the subtitle already says it.
    private func spokenState(running: Bool) -> String {
        let text = NextRunFormat.subtitle(routine, running: running)
        let status = StatusDot.status(of: routine, in: model.scheduler)
        return text.localizedCaseInsensitiveContains(status) ? text : "\(text), \(status)"
    }

}

/// Running, last run failed, last run fine, or off.
struct StatusDot: View {
    @Environment(AppModel.self) private var model
    let routine: Routine

    var body: some View {
        // One history read for both the colour and the spoken state.
        let last = Self.lastRun(of: routine, in: model.scheduler)
        let active = model.scheduler.hasActiveSession(routine.id)
        let failed = !active && last?.showsFailure == true
        StatusMark(color: active ? .blue : failed ? .red : routine.enabled ? .green : Color.secondary.opacity(0.5),
                   failed: failed)
            .accessibilityElement()
            .accessibilityLabel(Self.status(of: routine, in: model.scheduler, last: last))
    }

    /// The latest run that is not a skip: a skipped slot says nothing about how the
    /// routine is doing. Uses the scheduler's history snapshot.
    static func lastRun(of routine: Routine, in scheduler: Scheduler) -> RunRecord? {
        _ = scheduler.historyVersion
        return scheduler.records(for: routine.id).first { !$0.isSkip }
    }

    static func status(of routine: Routine, in scheduler: Scheduler) -> String {
        status(of: routine, in: scheduler, last: lastRun(of: routine, in: scheduler))
    }

    private static func status(of routine: Routine, in scheduler: Scheduler, last: RunRecord?) -> String {
        if scheduler.hasActiveSession(routine.id) { return "Running" }
        if let last, last.showsFailure { return "Last run: \(last.outcome.title)" }
        return routine.isScheduleComplete ? "Schedule complete" : routine.enabled ? "On schedule" : "Paused"
    }
}

extension Color {
    /// Secondary text the app draws. The system `.secondary` measured under 4.5:1
    /// on Liquid Glass in watch-me-sleep's identical panel and on translate-like-me's
    /// settings forms; this keeps the softer look at a readable contrast
    /// (claude-config docs/macos-apps.md).
    static let secondaryText = Color.primary.opacity(0.66)

    /// Error text. The system red measures 3.6:1 on a light window, under the
    /// 4.5:1 text needs; this is Apple's increased-contrast shade in light mode
    /// and the system color in dark, where it already passes.
    static let errorText = adaptive(light: NSColor(srgbRed: 215 / 255, green: 0, blue: 21 / 255, alpha: 1),
                                    dark: .systemRed)

    private static func adaptive(light: NSColor, dark: NSColor) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
        })
    }
}

/// When a routine runs next: relative within a day ("in 3 hours"), else a short
/// date without the year ("Mon, Oct 12, 10:15 AM"), which fits one line.
enum NextRunFormat {
    static func subtitle(_ routine: Routine, running: Bool) -> String {
        if running { return "Running on \(routine.harness.title)" }
        if routine.isScheduleComplete { return "\(routine.harness.title), schedule complete" }
        guard routine.enabled, let next = routine.nextFire else { return "\(routine.harness.title), paused" }
        return "\(routine.harness.title), next run \(string(next))"
    }

    static func string(_ date: Date, now: Date = .now) -> String {
        if date.timeIntervalSince(now) < 24 * 3600 {
            return date.formatted(.relative(presentation: .numeric))
        }
        return date.formatted(.dateTime.weekday(.abbreviated).month(.abbreviated).day().hour().minute())
    }
}
