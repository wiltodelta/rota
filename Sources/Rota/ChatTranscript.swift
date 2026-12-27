import AppKit
import RotaCore
import SwiftUI

/// Normalized sessions display ordered entries with durable IDs. Legacy logs
/// keep their inferred turn layout until those sessions leave history.
struct ChatTranscript: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let items: [TranscriptItem]
    let running: Bool
    let record: RunRecord
    var sending: [String] = []
    var structured = false
    var hasEarlier = false
    var loadingEarlier = false
    var loadEarlier: () -> Void = {}
    /// Whether the chat stays at its end as messages arrive, or the user is reading further up.
    var followingChanged: (Bool) -> Void = { _ in }
    var questionDraft: QuestionDraft?
    var questionRevealRequest = 0
    var submitAnswer: ((QuestionAnswer) async throws -> Void)?
    @State private var expandedTools: Set<Int> = []
    @State private var expandedChains: Set<Int> = []
    @State private var scroll = TranscriptScrollState()
    @State private var viewport = TranscriptViewport()
    @State private var pageAnchor: TranscriptViewport.Anchor?

    private var working: Bool { running && record.terminalState != .waiting }

    private var closingNote: TranscriptItem? {
        guard !running, record.endedAt != nil, let last = items.last, last.kind == .status,
              last.text.hasPrefix(record.outcome.title + " after ") else { return nil }
        return last
    }

    var body: some View {
        let turns = structured ? [] : TranscriptTurn.group(items)
        // The last status belongs to the footer, not a second transcript row.
        let visibleItems = structured && closingNote != nil ? Array(items.dropLast()) : items
        let rows = structured ? ChatRow.group(visibleItems) : []
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: metrics.points(22)) {
                        if let notice = record.compatibilityNotice {
                            CompatibilityNotice(text: notice)
                        }
                        if hasEarlier {
                            Button(interfaceTitle: loadingEarlier ? "Loading…" : "Load Earlier Messages") {
                                scroll.following = false
                                pageAnchor = viewport.capture()
                                loadEarlier()
                            }
                            .disabled(loadingEarlier)
                            .frame(maxWidth: .infinity)
                            .accessibilityIdentifier("loadEarlierMessages")
                        }
                        if structured {
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                                    let tight = index > 0 && rows[index - 1].isStepWork && row.isStepWork
                                    structuredRow(row)
                                        .id(row.id)
                                        .background(TranscriptMarker(id: row.id, viewport: viewport))
                                        .padding(.top, index == 0 ? 0 : metrics.points(tight ? 8 : 22))
                                }
                            }
                            if working {
                                WorkingLabel(since: model.scheduler.runStartedAt(record))
                            } else if record.endedAt != nil {
                                TurnFooter(record: record, status: closingNote?.text)
                            }
                        } else {
                            ForEach(Array(turns.enumerated()), id: \.element.id) { index, turn in
                                TurnView(turn: turn, isLast: index == turns.count - 1, running: working,
                                         only: turns.count == 1, record: record,
                                         willToggle: { prepareDisclosure(id: turn.id) })
                                    .id(turn.id)
                                    .background(TranscriptMarker(id: turn.id, viewport: viewport))
                            }
                        }
                        if !structured && turns.isEmpty && working {
                            WorkingLabel(since: model.scheduler.runStartedAt(record))
                        }
                        ForEach(Array(sending.enumerated()), id: \.offset) { _, text in
                            VStack(alignment: .trailing, spacing: metrics.points(4)) {
                                UserBubble(text: text).opacity(0.6)
                                Text("Sending\u{2026}").font(model.chatText.small).foregroundStyle(Color.secondaryText)
                            }
                            .frame(maxWidth: .infinity, alignment: .trailing)
                        }
                    }
                    .scrollTargetLayout()
                    // The form keeps a measured height even when transcript rows are offscreen.
                    if let questionDraft, let submitAnswer {
                        QuestionCard(draft: questionDraft, submit: submitAnswer)
                            .id(Int.min + 1)
                            .background(TranscriptMarker(id: Int.min + 1, viewport: viewport))
                            .padding(.top, metrics.points(22))
                    }
                    Color.clear.frame(height: metrics.points(1))
                        .padding(.top, questionDraft == nil ? metrics.points(22) : 0)
                        .id(Int.min)
                        .background(TranscriptMarker(id: Int.min, viewport: viewport))
                }
                .padding(.horizontal, metrics.points(24))
                .padding(.top, metrics.points(20))
                .padding(.bottom, metrics.points(questionDraft == nil ? 20 : 6))
                .frame(maxWidth: metrics.points(760))
                .frame(maxWidth: .infinity)
            }
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .onScrollPhaseChange { _, phase, context in
                let wasInteracting = scroll.interacting
                let geometry = context.geometry
                let atEnd = geometry.contentOffset.y + geometry.containerSize.height >= geometry.contentSize.height - 60
                if scroll.changePhase(phase, atEnd: atEnd) { viewport.cancel() }
                if wasInteracting || scroll.interacting, !scroll.following { viewport.remember() }
            }
            // Follow the session only while the reader is at its end, as super.engineering does;
            // scrolled up to read, they keep their place and get a button back down.
            .onScrollGeometryChange(for: TranscriptScrollSpot.self) { geometry in
                TranscriptScrollSpot(offset: geometry.contentOffset.y, height: geometry.contentSize.height,
                                     viewportHeight: geometry.containerSize.height,
                                     atEnd: geometry.contentOffset.y + geometry.containerSize.height
                                         >= geometry.contentSize.height - 60)
            } action: { old, new in
                if viewport.isFollowingEnd {
                    viewport.layoutChanged()
                } else if new.height != old.height {
                    if !scroll.interacting, let anchor = viewport.anchorForUpdate() {
                        viewport.restoreAfterLayout(anchor)
                    }
                } else if new.offset != old.offset {
                    // Layout estimates are not user scrolls and must not restart following.
                    scroll.moved(atEnd: new.atEnd)
                    if !scroll.following { viewport.remember() }
                }
            }
            .onChange(of: questionDraft.map { "\($0.question.id):\($0.fieldIndex)" }) { _, step in
                if step != nil {
                    scroll.following = false
                    scrollToEnd(proxy)
                }
            }
            .onChange(of: model.keyboard.page) { _, page in
                guard let page, let atEnd = viewport.page(down: page.down) else { return }
                scroll.following = atEnd
            }
            .onChange(of: questionRevealRequest) {
                scroll.following = false
                scrollToEnd(proxy)
            }
            .onChange(of: items) {
                if scroll.following { scrollToEnd(proxy) }
                guard !scroll.following, !viewport.isFollowingEnd else { return }
                if let anchor = pageAnchor {
                    // Find the old row after a prepend, then restore its pixel offset. A proxy scroll
                    // as well would land last, on SwiftUI's own estimate of the same place.
                    let mapped = TranscriptViewport.Anchor(id: ChatRow.visibleID(for: anchor.id, in: rows),
                                                           offset: anchor.offset, point: anchor.point)
                    viewport.restoreAfterLayout(mapped)
                    pageAnchor = nil
                } else if let anchor = viewport.anchorForUpdate() {
                    viewport.restoreAfterLayout(anchor)
                }
            }
            .onChange(of: metrics) {
                if scroll.following || viewport.isFollowingEnd {
                    scrollToEnd(proxy)
                } else if let anchor = viewport.anchorForUpdate() {
                    proxy.scrollTo(anchor.id, anchor: anchor.point)
                    viewport.restoreAfterLayout(anchor)
                }
            }
            .onDisappear { viewport.cancel() }
            .onChange(of: scroll.following, initial: true) { _, following in followingChanged(following) }
            .onChange(of: sending.count) { if scroll.following { scrollToEnd(proxy) } }
            .onAppear {
                scroll.following = questionDraft == nil
                scrollToEnd(proxy)
            }
            .overlay(alignment: .bottom) {
                // A pending form occupies this viewport; the floating jump button
                // would cover its fields at the minimum window height.
                if !scroll.following, questionDraft == nil {
                    Button {
                        scroll.following = true
                        scrollToEnd(proxy)
                    } label: {
                        Image(systemName: "arrow.down")
                            .interfaceSystemFont(size: 13, weight: .semibold)
                            .frame(width: metrics.points(30), height: metrics.points(30))
                            .modifier(ControlSurface(shape: Circle()))
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, metrics.points(12))
                    .help("Scroll to the latest")
                    .accessibilityLabel("Scroll to the latest")
                    .accessibilityIdentifier("scrollToLatest")
                }
            }
        }
        .environment(\.sessionLogURL, record.logPath.map { URL(fileURLWithPath: $0) })
        .background(Color(nsColor: .textBackgroundColor))
    }

    @ViewBuilder
    private func structuredRow(_ row: ChatRow) -> some View {
        switch row {
        case .single(.note(let item)):
            // A container, so a table or link inside keeps its own identifier.
            TranscriptRow(item: item, record: record, willToggle: { prepareDisclosure(id: row.id) })
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("transcriptItem-\(item.id)")
        case .single(.tools(let calls)):
            ToolCallsView(calls: calls, expanded: $expandedTools.groupExpansion(
                id: row.id, memberIDs: calls.map(\.id), willToggle: { prepareDisclosure(id: row.id) }))
        case .workChain(let chain):
            let memberIDs = chain.flatMap { $0.items.map(\.id) }
            WorkChainView(id: row.id, rows: chain, expanded: Binding(
                get: { memberIDs.contains { expandedChains.contains($0) || expandedTools.contains($0) } },
                set: { expanded in
                    prepareDisclosure(id: row.id)
                    if expanded {
                        expandedChains.insert(row.id)
                    } else {
                        expandedChains.subtract(memberIDs)
                        expandedTools.subtract(memberIDs)
                    }
                }), expandedTools: $expandedTools, viewport: viewport, willToggle: { prepareDisclosure(id: $0) })
        }
    }

    private func prepareDisclosure(id: Int) {
        scroll.following = false
        viewport.cancel()
        if let anchor = viewport.capture(id: id) { viewport.restoreAfterLayout(anchor) }
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy) {
        viewport.followEnd()
        proxy.scrollTo(questionDraft == nil ? Int.min : Int.min + 1, anchor: .bottom)
    }
}

/// A normalized transcript keeps the adapter's order. It never infers a final
/// answer from the position of the last tool call.
private struct TranscriptRow: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let item: TranscriptItem
    let record: RunRecord
    var willToggle: () -> Void = {}
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: metrics.points(8)) {
            switch item.kind {
            case .user: UserBubble(text: item.text)
            case .agent:
                // The message as the agent wrote it, Markdown included.
                AgentHeader(record: record, item: item.id, copy: item.text, hovering: hovering)
                AnswerView(item: item)
            case .tool:
                HStack(alignment: .firstTextBaseline, spacing: metrics.points(6)) {
                    Image(systemName: "wrench.and.screwdriver")
                    Text(item.text).textSelection(.enabled)
                }
                .font(model.chatText.small)
                .foregroundStyle(Color.secondaryText)
            case .plan: PlanCard(steps: PlanStep.parse(item.text))
            case .reasoning: ReasoningView(text: item.text, willToggle: willToggle)
            case .output: ToolOutputView(item: item)
            case .status, .error:
                if let title = TranscriptService.title(item.text) {
                    DisclosureGroup(title) {
                        Text(item.text).font(model.chatText.smallCode).textSelection(.enabled)
                    }
                    .font(model.chatText.small)
                    .foregroundStyle(Color.secondaryText)
                    .accessibilityIdentifier("serviceEvent-\(item.id)")
                } else {
                    NoteView(item: item)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onHover { hovering = $0 }
    }
}

private struct TurnView: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let turn: TranscriptTurn
    let isLast: Bool
    let running: Bool
    /// The session's only turn, whose length is the session's.
    let only: Bool
    let record: RunRecord
    var willToggle: () -> Void = {}
    @State private var hovering = false

    private var live: Bool { isLast && running }
    private var finished: Bool { isLast && !running && record.endedAt != nil }

    /// The status line the footer shows, when the turn ends on one.
    private var closingNote: TranscriptItem? {
        guard finished, let last = turn.notes.last, last.kind == .status else { return nil }
        return last
    }

    var body: some View {
        VStack(alignment: .leading, spacing: metrics.points(12)) {
            if let prompt = turn.prompt {
                UserBubble(text: prompt.text)
            }
            // The agent's part alone shows its Copy button; the prompt has its own.
            VStack(alignment: .leading, spacing: metrics.points(12)) {
                if !turn.work.isEmpty || !turn.answer.isEmpty || live {
                    // A turn opens with its prompt, the first item of the run that answers it.
                    AgentHeader(record: record,
                                item: (turn.prompt ?? turn.work.first ?? turn.answer.first)?.id ?? .max,
                                copy: turn.answerMessages.map(\.text).joined(separator: "\n\n"),
                                hovering: hovering)
                        .padding(.top, metrics.points(4))
                }
                if !turn.work.isEmpty || live {
                    WorkSection(items: turn.work, live: live, since: model.scheduler.runStartedAt(record),
                                label: workLabel, willToggle: willToggle)
                }
                if let plan = turn.plan {
                    PlanCard(steps: PlanStep.parse(plan.text))
                }
                ForEach(turn.answerMessages) { AnswerView(item: $0) }
                ForEach(turn.notes.filter { $0 != closingNote }) { NoteView(item: $0) }
                if finished {
                    TurnFooter(record: record, status: closingNote?.text)
                }
            }
            .onHover { hovering = $0 }
        }
    }

    /// "Worked for 3m 12s" for a finished session's only turn, else the count of calls.
    private var workLabel: String {
        if only, finished, let ended = record.endedAt {
            return "Worked for " + Elapsed.short(ended.timeIntervalSince(record.startedAt))
        }
        let count = turn.toolCount
        return count == 1 ? "1 tool call" : "\(count) tool calls"
    }

}

private struct UserBubble: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let text: String

    @State private var hovering = false

    var body: some View {
        HStack(alignment: .bottom, spacing: metrics.points(6)) {
            Spacer(minLength: 80)
            let message = ChatMessage.decode(text)
            let receipt = QuestionReceipt.decode(message.text)
            if !message.text.isEmpty {
                CopyButton(text: receipt?.summary ?? message.text, help: "Copy Message")
                    .font(model.chatText.small)
                    .foregroundStyle(Color.secondaryText)
                    .opacity(hovering ? 1 : 0)
                    .padding(.bottom, metrics.points(9))
            }
            VStack(alignment: .leading, spacing: metrics.points(8)) {
                if let receipt {
                    Text(receipt.summary).textSelection(.enabled)
                    DisclosureGroup("Answered Question") {
                        ForEach(Array(receipt.questions.enumerated()), id: \.offset) { _, field in
                            Text(field.question).textSelection(.enabled)
                        }
                    }
                    .font(model.chatText.small)
                    .foregroundStyle(Color.secondaryText)
                    .accessibilityIdentifier("questionReceipt")
                } else if !message.text.isEmpty {
                    Text(message.text).textSelection(.enabled)
                }
                if !message.attachments.isEmpty { AttachmentChips(attachments: message.attachments) }
            }
                .font(model.chatText.body)
                .lineSpacing(model.chatText.bodyLineSpacing)
                .padding(.horizontal, metrics.points(14))
                .padding(.vertical, metrics.points(9))
                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: metrics.points(16)))
                .overlay {
                    RoundedRectangle(cornerRadius: metrics.points(16)).strokeBorder(Color.primary.opacity(0.06))
                }
        }
        .onHover { hovering = $0 }
    }
}

private struct AnswerView: View {
    @Environment(AppModel.self) private var model
    let item: TranscriptItem

    var body: some View {
        switch item.kind {
        case .output: ToolOutputView(item: item)
        default: MarkdownText(source: item.text).environment(\.sessionImageItemID, item.id)
        }
    }
}

/// Rota's notes inside the chat: a centered line between rules, or a framed error.
private struct NoteView: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let item: TranscriptItem

    var body: some View {
        if item.kind == .error {
            HStack(alignment: .firstTextBaseline, spacing: metrics.points(8)) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Color.errorText)
                Text(item.text).textSelection(.enabled)
                Spacer(minLength: 0)
            }
            .font(model.chatText.body)
            .padding(.horizontal, metrics.points(14))
            .padding(.vertical, metrics.points(10))
            .background(Color.errorText.opacity(0.06), in: RoundedRectangle(cornerRadius: metrics.points(10)))
            .overlay { RoundedRectangle(cornerRadius: metrics.points(10)).strokeBorder(Color.errorText.opacity(0.45)) }
        } else {
            HStack(spacing: metrics.points(10)) {
                Hairline()
                Text(item.text)
                    .font(model.chatText.small)
                    .foregroundStyle(Color.secondaryText)
                    .textSelection(.enabled)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .layoutPriority(1)
                Hairline()
            }
        }
    }
}

/// One completion line with its time, outcome and duration, under a finished turn.
private struct TurnFooter: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let record: RunRecord
    let status: String?
    var body: some View {
        HStack(spacing: metrics.points(10)) {
            // Capitalize legacy status text at the start of this clause.
            let time = record.nativeOffset == nil ? record.endedAt : record.lastActivityAt
            Text([time?.formatted(date: .omitted, time: .shortened),
                  record.isReconnecting ? record.statusTitle
                      : status.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? record.outcome.title]
                .compactMap { $0 }.joined(separator: " \u{00B7} "))
                .foregroundStyle(record.showsFailure ? Color.errorText : Color.secondaryText)
            Hairline()
        }
        .font(model.chatText.small)
        .accessibilityIdentifier("transcriptCompletion")
    }
}

/// The clock before the session has written anything.
private struct WorkingLabel: View {
    @Environment(AppModel.self) private var model
    let since: Date?

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            Text("Working for " + Elapsed.short(since.map { context.date.timeIntervalSince($0) } ?? 0))
                .monospacedDigit()
                .foregroundStyle(Color.secondaryText)
                .shimmering()
        }
        .font(model.chatText.small)
    }
}
