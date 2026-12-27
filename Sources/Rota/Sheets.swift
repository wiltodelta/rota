import RotaCore
import SwiftUI

struct NewRoutineSheet: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    // A routine made here runs on its schedule from the start; only imports start off.
    @State private var draft = Routine(id: "", name: "", workingDirectory: "", schedule: "0 9 * * 1-5",
                                       enabled: true, prompt: "", scheduledAt: RoutineScheduleForm.suggestedDate(),
                                       repeats: false)

    @State private var saveFailure: String?

    private var identifierTaken: Bool { model.scheduler.routine(draft.id) != nil }

    var body: some View {
        // A taken id is said under its field.
        let problem = Self.problem(draft)
        VStack(alignment: .leading, spacing: 0) {
            SheetTitle(text: "New Routine")
            RoutineForm(draft: $draft, skillTaken: identifierTaken)
            SheetButtons(problem: problem, failure: saveFailure) {
                Button(interfaceTitle: "Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(interfaceTitle: "Add") {
                    if draft.name.isEmpty { draft.name = draft.id }
                    let (id, saving) = (draft.id, model.scheduler.save(draft))
                    Task {
                        guard await saving.value else { return saveFailure = model.takeError() }
                        model.selection = .routine(id)
                        dismiss()
                    }
                }
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("addRoutine")
                .disabled(problem != nil || identifierTaken)
            }
        }
        // Fits the window at its minimum height; the form scrolls inside.
        .frame(width: metrics.sheetWidth(560))
        .frame(minHeight: 360, idealHeight: metrics.points(520))
        .showsOwnErrors()
        .onChange(of: draft.id) { fillPrompt() }
        .onChange(of: draft.workingDirectory) { fillPrompt() }
        .onChange(of: draft.harness) {
            if !draft.harness.isAgent, draft.prompt == generatedPrompt {
                draft.prompt = ""
                generatedPrompt = ""
            } else if draft.harness.isAgent {
                fillPrompt()
            }
        }
    }

    /// The shared check, in the field's own words: an agent routine's id is its skill.
    static func problem(_ draft: Routine) -> String? {
        if draft.id.isEmpty {
            return draft.harness.isAgent ? "Enter the project skill this routine runs, such as weekly-report."
                : "Give the routine an ID, such as weekly-backup."
        }
        if !Routine.isValidID(draft.id) {
            return (draft.harness.isAgent ? "A skill name" : "An ID") + " is lowercase letters, digits, - and _."
        }
        return draft.problem(checkingID: false)
    }

    /// Keeps the prompt on the standard handoff until the user writes their own.
    @State private var generatedPrompt = ""

    private func fillPrompt() {
        guard draft.harness.isAgent, draft.prompt.isEmpty || draft.prompt == generatedPrompt,
              !draft.id.isEmpty, !draft.workingDirectory.isEmpty else { return }
        generatedPrompt = Routine.defaultPrompt(skill: draft.id, workingDirectory: draft.workingDirectory)
        draft.prompt = generatedPrompt
    }
}

/// A sheet's title above its form, in the import sheet's type.
struct SheetTitle: View {
    @Environment(\.interfaceScale) private var metrics
    let text: String

    var body: some View {
        Text(text)
            .interfaceFont(.title2).fontWeight(.semibold)
            .padding(.horizontal, metrics.points(20))
            .padding(.top, metrics.points(18))
    }
}

/// What keeps a sheet from saving, or why saving failed: an alert would wait behind the sheet.
struct SheetMessage: View {
    let problem: String?
    let failure: String?

    var body: some View {
        if let text = problem ?? failure {
            Text(text)
                .interfaceFont(.callout)
                .foregroundStyle(problem == nil ? Color.errorText : Color.secondaryText)
                .lineLimit(2)
                .help(text)
                .accessibilityIdentifier("sheetProblem")
        }
    }
}

extension View {
    /// A sheet that says why its save failed; the window's alert waits until it closes.
    func showsOwnErrors() -> some View { modifier(OwnErrors()) }
}

private struct OwnErrors: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        content.onAppear { model.sheetShowsErrors = true }
            .onDisappear { model.sheetShowsErrors = false }
    }
}

extension AppModel {
    /// Takes the core's last error for a sheet to show, so the window does not show it again.
    func takeError() -> String {
        defer { scheduler.lastError = nil }
        return scheduler.lastError ?? "Couldn't save the routine. Try again."
    }
}

/// A sheet's button row, with what still keeps it from saving, or why saving failed, on the left.
struct SheetButtons<Buttons: View>: View {
    @Environment(\.interfaceScale) private var metrics
    let problem: String?
    var failure: String?
    @ViewBuilder let buttons: Buttons

    var body: some View {
        HStack {
            SheetMessage(problem: problem, failure: failure)
            Spacer(minLength: 12)
            buttons
        }
        .padding(metrics.points(16))
    }
}
