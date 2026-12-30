import RotaCore
import SwiftUI

/// A routine: when it runs next, the switch that pauses it, Run Now, and its
/// sessions. Its settings change rarely, so they live in a sheet.
struct RoutineDetail: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let routine: Routine

    private var records: [RunRecord] {
        _ = model.scheduler.historyVersion
        return model.scheduler.records(for: routine.id)
    }

    var body: some View {
        VStack(spacing: 0) {
            header
                .padding(.horizontal, metrics.points(20))
                .padding(.vertical, metrics.points(14))
            Divider()
            List(records) { record in
                SessionHistoryRow(record: record)
            }
            .overlay {
                if records.isEmpty {
                    ContentUnavailableView {
                        Label("No sessions yet", systemImage: "bubble.left.and.text.bubble.right")
                            .interfaceFont(.title2)
                    } description: {
                        Text("Each run becomes a session here. Choose Run Now to start one.")
                            .interfaceFont(.body)
                            .foregroundStyle(Color.secondaryText)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .sheet(isPresented: Binding(
            get: { model.editingRoutineID == routine.id },
            set: { if !$0 { model.editingRoutineID = nil } }
        )) { EditRoutineSheet(routine: routine) }
        .onAppear {
            // Development hook: open the editor for a capture script.
            if ProcessInfo.processInfo.environment["ROTA_OPEN_EDIT"] != nil { model.editingRoutineID = routine.id }
        }
    }

    private var header: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: metrics.points(12)) {
                summary.frame(minWidth: metrics.points(120))
                Spacer(minLength: 12)
                actions.fixedSize()
            }
            VStack(alignment: .leading, spacing: metrics.points(8)) {
                summary
                HStack {
                    Spacer(minLength: 0)
                    actions.fixedSize()
                }
            }
        }
    }

    private var summary: some View {
        VStack(alignment: .leading, spacing: metrics.points(3)) {
            Text(routine.scheduleDescription).interfaceFont(.callout)
            // Only the folder gives way when the line is short of room.
            HStack(spacing: 0) {
                // Refreshed, as in the sidebar: "in 3 hours" goes stale while the routine stays open.
                TimelineView(.periodic(from: .now, by: 30)) { _ in
                    Text("\(state) \u{00B7} \(harness) \u{00B7} ")
                }
                .layoutPriority(1)
                Text(routine.workingDirectory).truncationMode(.middle)
            }
            .interfaceFont(.caption)
            .foregroundStyle(Color.secondaryText)
            .lineLimit(1)
        }
    }

    private var actions: some View {
        GlassControls(spacing: metrics.points(12)) {
            HStack(spacing: metrics.points(12)) {
                // Labeled, so the switch says what it pauses rather than reading as "On".
                Toggle(isOn: Binding(
                    get: { routine.enabled },
                    set: { model.scheduler.setEnabled($0, for: routine.id) }
                )) {
                    Text("Scheduled").interfaceFont(.body)
                }
                .toggleStyle(.switch)
                .disabled(routine.isScheduleComplete)
                .help(routine.isScheduleComplete ? "Schedule complete; edit its scheduling settings to start again"
                      : routine.enabled ? "Runs on schedule; turn off to pause" : "Paused; turn on to run on schedule")
                .accessibilityIdentifier("routineEnabled")
                if model.scheduler.hasActiveSession(routine.id) {
                    Button(interfaceTitle: "Stop", systemImage: "stop.fill") { model.scheduler.stop(routine.id) }
                        .help("Stop the routine's running sessions (Command-.)")
                        .accessibilityIdentifier("stopRoutine")
                } else {
                    Button(interfaceTitle: "Run Now", systemImage: "play.fill") {
                        model.runNow(routine)
                    }
                    .help("Start a session now (Command-R)")
                    .accessibilityIdentifier("runNow")
                }
                Button(interfaceTitle: "Edit\u{2026}", systemImage: "slider.horizontal.3") {
                    model.editingRoutineID = routine.id
                }
                .help("Edit the routine's settings (Command-E)")
                .accessibilityIdentifier("editRoutine")
            }
        }
        .modifier(GlassActionStyle())
    }

    /// The same model title and separate effort as the routine's pickers.
    private var harness: String {
        ModelLabel.configuration(routine, models: model.settings.models)
    }

    /// "Next run Mon, Oct 12, 9:00 AM", or why it will not run.
    private var state: String {
        if routine.isScheduleComplete { return "Schedule complete" }
        guard routine.enabled else { return "Paused" }
        guard let next = routine.nextFire else { return "No upcoming run" }
        return "Next run \(NextRunFormat.string(next))"
    }
}

/// The routine's settings, edited as a draft and saved together.
struct EditRoutineSheet: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let routine: Routine
    /// The routine as the sheet opened; `routine` follows changes made elsewhere meanwhile.
    @State private var opened: Routine
    @State private var draft: Routine
    @State private var confirmingDelete: Routine?
    @State private var saveFailure: String?

    init(routine: Routine) {
        self.routine = routine
        _opened = State(initialValue: routine)
        _draft = State(initialValue: routine)
    }

    var body: some View {
        let problem = draft.problem(checkingID: false)
        VStack(alignment: .leading, spacing: 0) {
            SheetTitle(text: "Edit Routine")
            RoutineForm(draft: $draft)
            HStack {
                Button(interfaceTitle: "Delete Routine\u{2026}", role: .destructive) { confirmingDelete = routine }
                Spacer(minLength: 12)
                SheetMessage(problem: problem, failure: saveFailure)
                Button(interfaceTitle: "Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(interfaceTitle: "Save") {
                    let saving = model.scheduler.save(routine.applying(draft, since: opened))
                    Task { if await saving.value { dismiss() } else { saveFailure = model.takeError() } }
                }
                .accessibilityIdentifier("saveRoutine")
                .keyboardShortcut(.defaultAction)
                .disabled(draft == opened || problem != nil)
            }
            .padding(metrics.points(16))
        }
        // Fits the window at its minimum height; the form scrolls inside.
        .frame(width: metrics.sheetWidth(600))
        .frame(minHeight: 360, idealHeight: metrics.points(500))
        .routineDeleteConfirmation($confirmingDelete)
        .showsOwnErrors()
    }
}

extension AppModel {
    /// Runs the routine now and opens its session, unless the user went elsewhere meanwhile.
    func runNow(_ routine: Routine) {
        let shown = selection
        let launch = scheduler.run(routine, trigger: .manual)
        Task {
            _ = await launch.value
            if selection == shown { selection = latest(of: routine.id) }
        }
    }
}
