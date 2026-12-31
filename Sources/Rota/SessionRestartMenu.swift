import RotaCore
import SwiftUI

/// A one-session harness choice, shared by the header and the usage-limit suggestion.
struct SessionRestartMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(\.interfaceScale) private var metrics
    let record: RunRecord
    var identifier = "restartSession"
    @State private var restarting = false

    var body: some View {
        Menu {
            ForEach(model.agentChoices(), id: \.harness) { harness, installed in
                Button(harness.title) {
                    restarting = true
                    Task {
                        defer { restarting = false }
                        await model.restart(record, with: harness)
                    }
                }
                .disabled(!installed)
                .accessibilityIdentifier("restartWith-\(harness.rawValue)")
            }
        } label: {
            HStack(spacing: metrics.points(10)) {
                InterfaceButtonLabel(title: "Restart With…", symbol: "arrow.triangle.2.circlepath")
                Image(systemName: "chevron.down").interfaceSystemFont(size: 10, weight: .semibold)
            }
            .padding(.horizontal, metrics.points(12))
            .frame(minHeight: metrics.points(28))
            .modifier(ControlSurface(shape: Capsule()))
            .accessibilityElement(children: .combine)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .accessibilityLabel("Restart With…")
        .disabled(restarting || !model.scheduler.canRestart(record))
        .help(record.isReconnecting ? RunRecord.reconnectingHelp
            : "Start a new session with this conversation's context. "
            + "The same agent keeps its model, another one uses its default.")
        .accessibilityIdentifier(identifier)
    }
}

struct SessionLimitBanner: View {
    @Environment(\.interfaceScale) private var metrics
    let record: RunRecord

    var body: some View {
        VStack(alignment: .leading, spacing: metrics.points(8)) {
            WarningLabel(text: "Usage limit reached").fontWeight(.semibold).interfaceFont(.callout)
            Text("Continue with another agent. The routine keeps its own agent for scheduled runs.")
                .interfaceFont(.callout)
            SessionRestartMenu(record: record, identifier: "restartSessionAfterLimit").fixedSize()
        }
        .padding(metrics.points(14))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: metrics.points(10)))
        .padding(.horizontal, metrics.points(24))
        .padding(.top, metrics.points(12))
        .frame(maxWidth: metrics.points(760))
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sessionUsageLimit")
    }
}
