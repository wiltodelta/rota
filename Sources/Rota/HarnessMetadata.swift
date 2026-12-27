import RotaCore
import SwiftUI

/// A row's primary identity, with its existing status in a separate corner badge.
struct HarnessStatusIcon<Status: View>: View {
    @Environment(\.interfaceScale) private var metrics
    let harness: Harness
    let foreground: Color
    let status: Status

    init(harness: Harness, foreground: Color = .primary, @ViewBuilder status: () -> Status) {
        self.harness = harness
        self.foreground = foreground
        self.status = status()
    }

    var body: some View {
        HarnessLogo(harness: harness, size: 20, monochrome: true, foreground: foreground)
            .frame(width: metrics.points(SidebarIconColumn.width), height: metrics.points(SidebarIconColumn.width))
            .overlay(alignment: .bottomTrailing) {
                status
                    .padding(metrics.points(1.5))
                    .background(Color(nsColor: .windowBackgroundColor), in: Circle())
            }
    }
}

/// A finished or idle state's badge: a dot, or a cross for a failure, so red never carries it alone.
struct StatusMark: View {
    @Environment(\.interfaceScale) private var metrics
    let color: Color
    let failed: Bool

    var body: some View {
        Group {
            if failed {
                Image(systemName: "xmark.circle.fill").resizable()
                    .symbolRenderingMode(.palette)
                    .foregroundStyle(.white, color)
            } else {
                Circle().fill(color)
            }
        }
        .frame(width: metrics.points(failed ? 10 : 8), height: metrics.points(failed ? 10 : 8))
    }
}

/// A small activity badge whose contrast does not depend on a list's selection tint.
struct RunActivityIndicator: View {
    @Environment(\.interfaceScale) private var metrics
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        SpinnerArc(length: 0.72, lineWidth: metrics.points(1.2), color: colorScheme == .dark ? .white : .black)
            .padding(metrics.points(0.6))
            .frame(width: metrics.points(8), height: metrics.points(8))
            .accessibilityIdentifier("runActivityIndicator")
    }
}

/// A compact harness identity beside existing metadata, with its name kept in the text.
struct HarnessMetadata: View {
    @Environment(\.interfaceScale) private var metrics
    let harness: Harness
    let text: String

    var body: some View {
        HStack(spacing: metrics.points(4)) {
            HarnessLogo(harness: harness, size: 12, monochrome: true).fixedSize()
            Text(text)
        }
        .accessibilityElement(children: .combine)
    }
}

/// A harness's own mark (`HarnessLogos.xcassets`, sources in `docs/harness-logos.md`):
/// Claude in its orange, the others in the text color; a shell gets the terminal glyph.
struct HarnessLogo: View {
    @Environment(\.interfaceScale) private var metrics
    let harness: Harness
    var size: CGFloat = 14
    var monochrome = false
    var foreground = Color.primary

    var body: some View {
        Group {
            if harness == .shell {
                Image(systemName: "apple.terminal")
                    .resizable()
                    .scaledToFit()
            } else {
                Image("harness-" + harness.rawValue)
                    .resizable()
                    .renderingMode(.template)
                    .scaledToFit()
            }
        }
        .foregroundStyle(harness == .claude && !monochrome ? Color(red: 0xD9 / 255, green: 0x77 / 255, blue: 0x57 / 255)
                         : foreground)
        .frame(width: metrics.points(size), height: metrics.points(size))
        .accessibilityHidden(true)
    }
}
