import AppKit
import RotaCore
import SwiftUI

/// The tool calls and passing notes of a turn behind one rule, as
/// super.engineering lays out a turn: while it runs the rule reads "Working
/// for 12s" and shimmers, with the work shown under it; afterwards it reads
/// "Worked for 3m 12s" and folds the work away. Calls in a row become one line
/// that says what they did ("ran 2 commands, read 1 file").
struct WorkSection: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let items: [TranscriptItem]
    let live: Bool
    /// When the live turn's run started; the clock counts from it.
    let since: Date?
    let label: String
    var willToggle: () -> Void = {}
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: metrics.points(6)) {
            HStack(spacing: metrics.points(10)) {
                Hairline()
                Group {
                    if live {
                        // A status while the turn works, not a disabled control: disabling dims the text.
                        TimelineView(.periodic(from: .now, by: 1)) { context in
                            let seconds = since.map { context.date.timeIntervalSince($0) } ?? 0
                            Text("Working for " + Elapsed.short(seconds))
                                .monospacedDigit()
                                .shimmering()
                        }
                    } else {
                        Button {
                            willToggle()
                            expanded.toggle()
                        } label: {
                            HStack(spacing: metrics.points(5)) {
                                Text(label)
                                Image(systemName: "chevron.right")
                                    .interfaceFont(.caption2).fontWeight(.semibold)
                                    .rotationEffect(.degrees(expanded ? 90 : 0))
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(expanded ? "Hide the steps" : "Show the steps")
                        .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                    }
                }
                .foregroundStyle(Color.secondaryText)
                .accessibilityIdentifier("workToggle")
                Hairline()
            }
            .font(model.chatText.small)
            if expanded || live {
                let rows = WorkRow.group(items)
                VStack(alignment: .leading, spacing: metrics.points(4)) {
                    ForEach(rows) { row in
                        switch row {
                        case .note(let item): WorkNoteView(item: item, willToggle: willToggle)
                        case .tools(let calls):
                            ToolRunRow(calls: calls, live: live && row.id == rows.last?.id, willToggle: willToggle)
                        }
                    }
                }
                .padding(.leading, metrics.points(4))
            }
        }
    }
}

/// One transcript entry, or adjacent tool calls sharing a disclosure row.
enum WorkRow: Identifiable {
    case note(TranscriptItem)
    case tools([TranscriptItem])

    var id: Int {
        switch self {
        case .note(let item): return item.id
        case .tools(let calls): return calls.first?.id ?? -1
        }
    }

    var items: [TranscriptItem] {
        switch self {
        case .note(let item): [item]
        case .tools(let calls): calls
        }
    }

    /// Paging can prepend calls to the first group; map its previous row ID to the new header.
    static func visibleID(for id: Int, in rows: [WorkRow]) -> Int {
        rows.first { $0.items.contains { $0.id == id } }?.id ?? id
    }

    static func group(_ items: [TranscriptItem]) -> [WorkRow] {
        var rows: [WorkRow] = []
        var calls: [TranscriptItem] = []
        for raw in items where !raw.isEmptyReasoning {
            let item = raw.presented
            if item.kind.canJoinToolGroup {
                calls.append(item)
                continue
            }
            if !calls.isEmpty {
                rows.append(.tools(calls))
                calls = []
            }
            rows.append(.note(item))
        }
        if !calls.isEmpty { rows.append(.tools(calls)) }
        return rows
    }

    var isStepWork: Bool {
        switch self {
        case .tools: return true
        case .note(let item): return item.kind == .reasoning
        }
    }
}

/// Collapses multi-cycle runs of reasoning and tool groups (`>= 3` work rows) into
/// one quiet disclosure row, while leaving 1-2 step rows directly accessible.
enum ChatRow: Identifiable {
    case single(WorkRow)
    case workChain([WorkRow])

    var id: Int {
        switch self {
        case .single(let row): return row.id
        case .workChain(let rows): return rows.first?.id ?? -1
        }
    }

    var items: [TranscriptItem] {
        switch self {
        case .single(let row): return row.items
        case .workChain(let rows): return rows.flatMap(\.items)
        }
    }

    var isStepWork: Bool {
        switch self {
        case .single(let row): return row.isStepWork
        case .workChain: return true
        }
    }

    static func visibleID(for id: Int, in rows: [ChatRow]) -> Int {
        rows.first { $0.containsItem(id: id) }?.id ?? id
    }

    private func containsItem(id: Int) -> Bool {
        switch self {
        case .single(let row): return row.items.contains { $0.id == id }
        case .workChain(let rows): return rows.contains { $0.items.contains { $0.id == id } }
        }
    }

    static func group(_ items: [TranscriptItem]) -> [ChatRow] {
        let base = WorkRow.group(TranscriptOrder.alignSameStepReasoning(items))
        var result: [ChatRow] = []
        var run: [WorkRow] = []
        func flush() {
            if run.count >= 3 {
                result.append(.workChain(run))
            } else {
                result.append(contentsOf: run.map(ChatRow.single))
            }
            run = []
        }
        for row in base {
            if row.isStepWork {
                run.append(row)
            } else {
                flush()
                result.append(.single(row))
            }
        }
        flush()
        return result
    }

    static func chainSummary(_ rows: [WorkRow]) -> (symbol: String, title: String) {
        var toolLines: [String] = []
        var thoughts = 0
        for row in rows {
            for item in row.items {
                if item.kind == .tool { toolLines.append(item.text) }
                if item.kind == .reasoning { thoughts += 1 }
            }
        }
        if toolLines.isEmpty && thoughts == 0 {
            let fallback = ToolCallsView.descriptor([])
            return (fallback.symbol, fallback.title)
        }
        let symbol = toolLines.isEmpty ? "ellipsis.bubble" : ToolStep.dominant(toolLines).symbol
        var parts: [String] = []
        if !toolLines.isEmpty { parts.append(ToolStep.summary(toolLines).capitalizedFirst) }
        if thoughts > 0 { parts.append(thoughts == 1 ? "1 reasoning step" : "\(thoughts) reasoning steps") }
        return (symbol, parts.joined(separator: " \u{00B7} "))
    }
}

extension Binding where Value == Set<Int> {
    @MainActor
    func groupExpansion(id: Int, memberIDs: [Int], willToggle: @escaping () -> Void) -> Binding<Bool> {
        Binding<Bool>(
            get: { memberIDs.contains { wrappedValue.contains($0) } },
            set: { open in
                willToggle()
                if open { wrappedValue.insert(id) } else { wrappedValue.subtract(memberIDs) }
            })
    }
}

struct WorkChainView: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let id: Int
    let rows: [WorkRow]
    @Binding var expanded: Bool
    @Binding var expandedTools: Set<Int>
    let viewport: TranscriptViewport
    var willToggle: (Int) -> Void = { _ in }

    var body: some View {
        let summary = ChatRow.chainSummary(rows)
        VStack(alignment: .leading, spacing: metrics.points(8)) {
            StepDisclosureButton(symbol: summary.symbol, title: summary.title, expanded: $expanded)
                .font(model.chatText.small)
                .foregroundStyle(Color.secondaryText)
                .accessibilityIdentifier("workChain-\(id)")
                .help(expanded ? "Hide the steps" : "Show the steps")
            if expanded {
                VStack(alignment: .leading, spacing: metrics.points(8)) {
                    ForEach(rows) { subRow in
                        Group {
                            switch subRow {
                            case .note(let item):
                                ReasoningView(text: item.text, willToggle: { willToggle(subRow.id) })
                            case .tools(let calls):
                                ToolCallsView(calls: calls, expanded: $expandedTools.groupExpansion(
                                    id: subRow.id, memberIDs: calls.map(\.id),
                                    willToggle: { willToggle(subRow.id) }))
                            }
                        }
                        .background {
                            if subRow.id != id { TranscriptMarker(id: subRow.id, viewport: viewport) }
                        }
                    }
                }
                .padding(.leading, metrics.points(14))
                .overlay(alignment: .leading) {
                    Rectangle().fill(Color(nsColor: .separatorColor)).frame(width: 1)
                        .padding(.leading, metrics.points(5))
                }
            }
        }
    }
}

/// Calls in a row: one call as itself, several as what they did, unfolding into each call.
private struct ToolRunRow: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let calls: [TranscriptItem]
    /// The run the agent is in now: it shimmers.
    let live: Bool
    var willToggle: () -> Void = {}
    @State private var expanded = false

    var body: some View {
        let rawLines = calls.filter { $0.kind == .tool }.map(\.text)
        let expandable = calls.count > 1 || rawLines.isEmpty
        VStack(alignment: .leading, spacing: metrics.points(3)) {
            if !expandable {
                // One call reads as itself; there is nothing to unfold.
                header(rawLines, expandable: false).help(rawLines[0])
            } else {
                Button {
                    willToggle()
                    expanded.toggle()
                } label: { header(rawLines, expandable: true) }
                    .buttonStyle(.plain)
                    .help(expanded ? "Hide the calls" : "Show the calls")
                    .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            }
            if expanded, expandable {
                VStack(alignment: .leading, spacing: metrics.points(3)) {
                    ForEach(calls) { call in
                        if call.kind == .output {
                            ToolOutputView(item: call)
                        } else {
                            Text(call.text)
                                .font(model.chatText.smallCode)
                                .foregroundStyle(Color.secondaryText)
                                .lineLimit(2)
                                .help(call.text)
                        }
                    }
                }
                .padding(.leading, metrics.points(12))
                .overlay(alignment: .leading) {
                    // The rail the calls hang off, under the run's icon.
                    Rectangle().fill(Color(nsColor: .separatorColor)).frame(width: 1)
                        .padding(.leading, metrics.points(6))
                }
            }
        }
    }

    private func header(_ lines: [String], expandable: Bool) -> some View {
        let desc = ToolCallsView.descriptor(lines, live: live)
        return HStack(spacing: metrics.points(6)) {
            Image(systemName: desc.symbol)
                .frame(width: metrics.points(14))
            Text(desc.title)
                .font(desc.isCode ? model.chatText.smallCode : model.chatText.small)
                .shimmering(live)
                .lineLimit(1)
                .truncationMode(.tail)
            if expandable {
                Image(systemName: "chevron.right")
                    .interfaceFont(.caption2).fontWeight(.semibold)
                    .rotationEffect(.degrees(expanded ? 90 : 0))
            }
        }
        .foregroundStyle(Color.secondaryText)
        .contentShape(Rectangle())
    }
}

/// What the agent said along the way, quieter than its answer.
private struct WorkNoteView: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let item: TranscriptItem
    var willToggle: () -> Void = {}

    var body: some View {
        switch item.kind {
        case .reasoning: ReasoningView(text: item.text, willToggle: willToggle)
        default:
            Text(item.text)
                .font(model.chatText.small)
                .foregroundStyle(Color.secondaryText)
                .textSelection(.enabled)
                .padding(.vertical, metrics.points(2))
        }
    }
}

extension ToolStep {
    var symbol: String {
        switch self {
        case .read: return "doc.text"
        case .edit: return "pencil.line"
        case .search: return "magnifyingglass"
        case .execute: return "apple.terminal"
        case .fetch: return "globe"
        case .other: return "wrench.and.screwdriver"
        }
    }
}

extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}

/// "12s", "3m 12s", "1h 5m": an elapsed time as super.engineering's chat writes it.
enum Elapsed {
    static func short(_ interval: TimeInterval) -> String {
        Transcript.readable(seconds: max(0, Int(interval)))
    }
}

/// The agent's latest plan in a turn: each step with its state, done ones struck through.
struct PlanCard: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(AppModel.self) private var model
    let steps: [PlanStep]

    var body: some View {
        VStack(alignment: .leading, spacing: metrics.points(6)) {
            let done = steps.filter { $0.status == .completed }.count
            HStack {
                Text("Plan").fontWeight(.semibold)
                Spacer()
                Text("\(done) of \(steps.count) done").foregroundStyle(Color.secondaryText)
            }
            .font(model.chatText.small)
            ForEach(Array(steps.enumerated()), id: \.offset) { _, step in
                HStack(alignment: .firstTextBaseline, spacing: metrics.points(8)) {
                    Image(systemName: Self.symbol(step.status))
                        .foregroundStyle(step.status == .inProgress ? Color.accentColor : Color.secondaryText)
                    Text(step.text)
                        .strikethrough(step.status == .completed)
                        .foregroundStyle(step.status == .completed ? Color.secondaryText : .primary)
                }
                .font(model.chatText.body)
                .accessibilityElement(children: .combine)
                .accessibilityValue(step.status == .completed ? "Done"
                                    : step.status == .inProgress ? "In progress" : "To do")
            }
        }
        .padding(metrics.points(12))
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay { RoundedRectangle(cornerRadius: metrics.points(10)).strokeBorder(Color.primary.opacity(0.12)) }
    }

    static func symbol(_ status: PlanStep.Status) -> String {
        switch status {
        case .pending: return "circle"
        case .inProgress: return "circle.dotted"
        case .completed: return "checkmark.circle.fill"
        }
    }
}

/// "Edited Footer.astro" for one call that writes a file; nil for anything else.
enum FileChangeTitle {
    static func title(_ line: String, live: Bool) -> String? {
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        guard parts.count == 2, parts[1].hasPrefix("/") || parts[1].hasPrefix("~") else { return nil }
        let name = URL(fileURLWithPath: parts[1]).lastPathComponent
        switch parts[0] {
        case "Edit", "MultiEdit", "search_replace": return (live ? "Editing " : "Edited ") + name
        case "Write", "write_file", "create_file": return (live ? "Writing " : "Wrote ") + name
        default: return nil
        }
    }
}

struct Hairline: View {
    @Environment(\.interfaceScale) private var metrics
    var body: some View {
        Rectangle()
            .fill(Color(nsColor: .separatorColor))
            .frame(height: metrics.points(1))
            .frame(maxWidth: .infinity)
    }
}
