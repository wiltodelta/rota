import AppKit
import RotaCore
import SwiftUI

/// The field under the chat: a rounded glass shell with a dense reading backing,
/// holding the message and, under it, what the session runs on, Stop while
/// it runs, and Send. Return sends, Option-Return starts a new line. It talks to
/// the live session where the harness allows it, continues a finished session
/// otherwise, and says where to go when neither works.
struct ChatComposer: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let record: RunRecord
    /// Called with each message sent, so the chat can show it until the session does.
    let sent: (String) -> Void
    /// Called when a message shown that way did not go through.
    let refused: (String) -> Void
    private var input: Binding<String> { model.draft(for: record) }

    private var text: String {
        get { input.wrappedValue }
        nonmutating set { input.wrappedValue = newValue }
    }
    @FocusState private var focused: Bool
    @State private var legacyModel: String?
    @State private var resolvedConfiguration: SessionConfiguration?
    @State private var resolvingConfiguration = false
    @State private var staging = false
    @State private var choosingFiles = false
    @State private var attachmentError: String?
    @State private var dropTargeted = false

    private var attachments: [ChatAttachment] {
        model.sessionAttachments[record.id] ?? []
    }

    private var hasQuestion: Bool { record.questions?.isEmpty == false }
    private var running: Bool { model.scheduler.isActive(record) }
    private var canSend: Bool {
        model.scheduler.acceptsMessage(record) && !staging
            && (!text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty)
    }

    var body: some View {
        Group {
            if hasQuestion || model.scheduler.canMessage(record) {
                VStack(alignment: .leading, spacing: metrics.points(8)) {
                    let replies = model.settings.sendableReplies
                    // A question or attention request asks for its own answer, and at
                    // 150% the banner, the replies and the field outgrow the minimum window.
                    if !hasQuestion, !record.showsAttentionBanner, !replies.isEmpty {
                        QuickReplyBar(replies: replies, enabled: model.scheduler.acceptsMessage(record),
                                      send: sendReply)
                            .padding(.horizontal, metrics.points(4))
                    }
                    box
                }
            } else if record.harness == .shell, !running {
                ShellDiscussionComposer(record: record)
            } else if let note {
                Text(note)
                    .interfaceFont(.callout)
                    .foregroundStyle(Color.secondaryText)
                    .frame(maxWidth: .infinity)
            }
        }
        // The chat's column, so the box lines up with the messages above it.
        .padding(.horizontal, metrics.points(24))
        .padding(.top, metrics.points(hasQuestion ? 2 : 6))
        .padding(.bottom, metrics.points(hasQuestion ? 8 : 16))
        .frame(maxWidth: metrics.points(760))
        .frame(maxWidth: .infinity)
        .background(Color(nsColor: .textBackgroundColor))
        // Session > Quick Replies.
        .onChange(of: model.keyboard.quickReply) { _, request in
            if let request { sendReply(request.reply) }
        }
        // A new model or effort for the next message resolves again.
        .task(id: [record.id.uuidString, record.model ?? "", record.effort ?? ""]) {
            // Selecting another session keeps keyboard focus in the sidebar.
            resolvedConfiguration = nil
            legacyModel = nil
            resolvingConfiguration = false
            if record.harness == .claude, !running, record.reportedEffort == nil,
               let routine = model.scheduler.routine(record.routineID) {
                resolvingConfiguration = true
                let executable = model.settings.executable(for: .claude)
                let resolved = await Task.detached {
                    ClaudeConfiguration.read(executable: executable, directory: routine.workingDirectory,
                                             model: record.model, effort: record.effort, resume: record.sessionID)
                }.value
                guard !Task.isCancelled else { return }
                resolvedConfiguration = resolved?.session
                resolvingConfiguration = false
            }
            // Only a session from before configurations were kept needs its log's header.
            if record.reportedModel == nil, record.model == nil, resolvedConfiguration?.model == nil,
               record.configurations == nil, let path = record.logPath {
                legacyModel = await Task.detached {
                    SessionConfiguration.recordedModel(log: URL(fileURLWithPath: path))
                }.value
            }
        }
    }

    private var box: some View {
        VStack(alignment: .leading, spacing: metrics.points(hasQuestion ? 6 : 10)) {
            if !attachments.isEmpty {
                AttachmentChips(attachments: attachments, remove: removeAttachment)
            }
            TextField(placeholder, text: input, axis: .vertical)
                .font(model.chatText.body)
                .lineSpacing(model.chatText.bodyLineSpacing)
                .lineLimit(hasQuestion ? 1...3 : 2...8)
                .textFieldStyle(.plain)
                .focused($focused)
                .onSubmit(send)
                // Return in the session list writes here; Escape goes back to the list.
                .onChange(of: model.keyboard.composerFocus) { focused = true }
                .onExitCommand { if model.sidebarShown { model.keyboard.focusList() } }
                .help(inputHelp)
                .accessibilityLabel("Message")
                .accessibilityIdentifier("composer")
            GlassControls(spacing: metrics.points(8)) {
                HStack(spacing: metrics.points(8)) {
                    configuration
                    Spacer(minLength: 8)
                    if staging {
                        ProgressView().controlSize(.small).frame(width: metrics.points(28), height: metrics.points(28))
                    } else {
                        RoundButton(symbol: "paperclip", filled: false, fill: .accentColor,
                                    foreground: Color.secondaryText, action: chooseAttachments)
                            .disabled(choosingFiles)
                            .help("Attach files, or drag them into this message")
                            .accessibilityLabel("Attach Files")
                            .accessibilityIdentifier("attachFiles")
                    }
                    // As super.engineering's: while the session works, its clock, and Stop in Send's
                    // place until there is something to send.
                    if running, let since = model.scheduler.runStartedAt(record) {
                        TimelineView(.periodic(from: .now, by: 1)) { context in
                            Text(Self.clock(context.date.timeIntervalSince(since)))
                                .interfaceFont(.callout).monospacedDigit()
                                .foregroundStyle(Color.secondaryText)
                        }
                    }
                    if running && !canSend {
                        StopRingButton { model.scheduler.stop(record.id) }
                            .help("Stop the session")
                            .accessibilityLabel("Stop")
                            .accessibilityIdentifier("composerStop")
                    } else {
                        RoundButton(symbol: "arrow.up", filled: canSend, fill: Color.accentColor,
                                    foreground: canSend ? .iconOnAccent : Color.secondaryText, action: send)
                            .disabled(!canSend)
                            .keyboardShortcut(.return, modifiers: .command)
                            .help("Send (Return)")
                            .accessibilityLabel("Send")
                            .accessibilityIdentifier("send")
                    }
                }
            }
            if record.hasBlockingQuestion {
                Text("Answer the question to send. Your draft is kept.")
                    .interfaceFont(.caption).foregroundStyle(Color.secondaryText)
                    .accessibilityIdentifier("composerBlockingNote")
            }
            if !model.scheduler.canMessage(record), !record.hasBlockingQuestion, let note {
                Text(note).interfaceFont(.caption).foregroundStyle(Color.secondaryText)
            }
            if let attachmentError {
                Text(attachmentError).interfaceFont(.caption).foregroundStyle(Color.errorText)
                    .accessibilityIdentifier("attachmentError")
            }
        }
        .modifier(ComposerBox(compact: hasQuestion, highlighted: focused || dropTargeted))
        .onTapGesture { focused = true }
        .dropDestination(for: URL.self) { urls, _ in
            guard !urls.isEmpty, !staging else { return false }
            addAttachments(urls)
            return true
        } isTargeted: { dropTargeted = $0 }
    }

    /// The model and effort: what the running session reported, else what the next message uses,
    /// which a session between runs picks here, each on its own.
    @ViewBuilder
    private var configuration: some View {
        let setup = ModelSetup(record: record, settings: model.settings)
        // The agent's default stands in only when no model was asked for.
        let fallback = resolvedConfiguration?.model ?? legacyModel ?? (record.model == nil ? setup.selected?.id : nil)
        let modelLabel = ModelLabel.model(record: record, models: model.settings.models, fallback: fallback)
        let effortLabel = resolvingConfiguration ? "Resolving…"
            : ModelLabel.effort(record, fallback: resolvedConfiguration?.effort)
        HStack(spacing: metrics.points(6)) {
            HarnessLogo(harness: record.harness)
            if model.scheduler.canConfigure(record) {
                ModelEffortPickers(setup: setup, modelLabel: modelLabel, effortLabel: effortLabel,
                                   identifier: "composer") {
                    model.scheduler.configure(record, model: $0, effort: $1)
                }
            } else {
                HStack(spacing: metrics.points(6)) {
                    Text(modelLabel).truncationMode(.middle)
                    if let effortLabel {
                        Text("·")
                        Text(effortLabel).fixedSize()
                    }
                }
                .interfaceFont(.callout)
                .foregroundStyle(Color.secondaryText)
                .lineLimit(1)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("composerModel")
                .help("The model and reasoning effort for this session.")
            }
        }
    }

    private func chooseAttachments() {
        guard !choosingFiles else { return }
        choosingFiles = true
        Task {
            defer { choosingFiles = false }
            let panel = NSOpenPanel()
            panel.title = "Attach Files"
            panel.prompt = "Attach"
            panel.canChooseDirectories = false
            panel.allowsMultipleSelection = true
            if await panel.begin() == .OK { addAttachments(panel.urls) }
        }
    }

    private func addAttachments(_ urls: [URL]) {
        guard !staging else { return }
        staging = true
        attachmentError = nil
        Task {
            defer { staging = false }
            do {
                let store = try model.scheduler.history.attachments(for: record)
                let files = try await Task.detached { try store.stage(urls) }.value
                guard model.scheduler.current(record.id, routineID: record.routineID) != nil else {
                    for file in files { try? store.discard(file) }
                    return
                }
                model.sessionAttachments[record.id, default: []].append(contentsOf: files)
                focused = true
            } catch {
                attachmentError = "Couldn't attach files: \(error.localizedDescription)"
            }
        }
    }

    private func removeAttachment(_ attachment: ChatAttachment) {
        do {
            try model.scheduler.history.attachments(for: record).discard(attachment)
            model.sessionAttachments[record.id]?.removeAll { $0.id == attachment.id }
            attachmentError = nil
        } catch {
            attachmentError = "Couldn't remove the attachment: \(error.localizedDescription)"
        }
    }

    /// "0:21", "12:05", "1:02:05".
    static func clock(_ interval: TimeInterval) -> String {
        let seconds = max(0, Int(interval))
        let minutes = String(format: "%02d", seconds / 60 % 60)
        let rest = String(format: "%02d", seconds % 60)
        return seconds >= 3600 ? "\(seconds / 3600):\(minutes):\(rest)" : "\(seconds / 60):\(rest)"
    }

    private var placeholder: String {
        running ? "Message the running session" : "Continue this session"
    }

    private var inputHelp: String {
        return "\(effect) Return sends, Option-Return starts a new line."
    }

    /// What sending does here, which differs by harness and state.
    private var effect: String {
        guard running else { return "Sends a new turn in this session." }
        return [.grok, .antigravity].contains(record.harness)
            ? "Answered after the current turn." : "Joins the current turn."
    }

    /// Why there is no field.
    private var note: String? {
        if record.isLost {
            return "Rota can't find this session's logs. Put them back to reconnect, or delete the session."
        }
        if record.needsReconciliation == true {
            return "Reconnecting to the session. Rota retries automatically "
                + "and then sends any message that did not go through."
        }
        if running, model.scheduler.current(record.id)?.terminalState != nil {
            return "Reply and approve actions in Terminal, or close its window to continue here. "
                + "Messages sync here automatically."
        }
        switch record.harness {
        case .shell:
            return running ? "Open in Terminal to type into the command." : nil
        default:
            return nil
        }
    }

    private func send() {
        guard canSend else { return }
        let (draft, files) = (text, attachments)
        guard deliver(draft.trimmingCharacters(in: .whitespacesAndNewlines), attachments: files, refusal: {
            // Back in front of whatever was typed meanwhile.
            text = text.isEmpty ? draft : draft + "\n\n" + text
            model.sessionAttachments[record.id] = files + attachments
        }) else { return }
        text = ""
        model.sessionAttachments[record.id] = nil
    }

    /// A quick reply goes out alone; the draft and its attachments wait.
    private func sendReply(_ reply: QuickReply) {
        guard model.scheduler.acceptsMessage(record) else { return }
        deliver(reply.text, attachments: [])
    }

    /// Shows the message at once and sends it in the background; false when it could not be prepared.
    @discardableResult
    private func deliver(_ text: String, attachments: [ChatAttachment], refusal: @escaping () -> Void = {}) -> Bool {
        do {
            let message = try ChatMessage(text: text, attachments: attachments).encoded()
            attachmentError = nil
            sent(message)
            let delivery = model.scheduler.message(message, to: record)
            Task {
                guard await !delivery.value else { return }
                refused(message)
                refusal()
                attachmentError = "The session cannot take a message right now. Your draft is kept."
            }
            return true
        } catch {
            attachmentError = "Couldn't prepare the message: \(error.localizedDescription)"
            return false
        }
    }
}

/// The field's rounded glass box, outlined in the accent color while it has focus or a drop over it.
struct ComposerBox: ViewModifier {
    @Environment(\.interfaceScale) private var metrics
    let compact: Bool
    let highlighted: Bool

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, metrics.points(16))
            .padding(.top, metrics.points(compact ? 10 : 14))
            .padding(.bottom, metrics.points(compact ? 8 : 10))
            .background {
                ComposerSurface(shape: RoundedRectangle(cornerRadius: metrics.points(20)))
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .overlay {
                RoundedRectangle(cornerRadius: metrics.points(20))
                    .strokeBorder(highlighted ? Color.accentColor.opacity(0.5) : Color.primary.opacity(0.08),
                                  lineWidth: highlighted ? 1.5 : 1)
            }
            .contentShape(RoundedRectangle(cornerRadius: metrics.points(20)))
    }
}

/// Decoration stays separate from the editor so appearance changes preserve its draft and focus.
private struct ComposerSurface: View {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    let shape: RoundedRectangle

    var body: some View {
        if #available(macOS 26, *), !reduceTransparency, contrast != .increased {
            ZStack {
                shape.fill(Color(nsColor: .textBackgroundColor).opacity(0.9))
                Color.clear.glassEffect(.regular, in: shape)
            }
        } else {
            shape.fill(Color(nsColor: .controlBackgroundColor))
                .overlay {
                    if contrast == .increased { shape.strokeBorder(Color.primary.opacity(0.5)) }
                }
        }
    }
}

/// Stop while the session works: a square in a circle, an arc running round it.
private struct StopRingButton: View {
    @Environment(\.interfaceScale) private var metrics
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack {
                Image(systemName: "stop.fill")
                    .interfaceSystemFont(size: 11, weight: .bold)
                    .foregroundStyle(Color.errorText)
                SpinnerArc(length: 0.28, lineWidth: 2, color: .orange)
                    .padding(metrics.points(1))
            }
            .frame(width: metrics.points(28), height: metrics.points(28))
            .modifier(ControlSurface(shape: Circle()))
        }
        .buttonStyle(.plain)
    }
}

/// A compact circular control, with an accent tint when a message is ready to send.
struct RoundButton: View {
    @Environment(\.interfaceScale) private var metrics
    let symbol: String
    let filled: Bool
    let fill: Color
    let foreground: Color
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .interfaceSystemFont(size: 13, weight: .bold)
                .foregroundStyle(foreground)
                .frame(width: metrics.points(28), height: metrics.points(28))
                .modifier(ControlSurface(shape: Circle(), tint: filled ? fill : nil))
        }
        .buttonStyle(.plain)
    }
}
