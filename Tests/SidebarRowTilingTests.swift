import AppKit
@testable import Rota
import SwiftUI
import XCTest

/// The table can grow a row and leave the rows below it in place, drawn over each other.
@MainActor final class SidebarRowTilingTests: XCTestCase {
    private struct Sidebar: View {
        let rowHeights: SidebarRowHeights

        var body: some View {
            List {
                ForEach(0..<6) { row in
                    VStack(alignment: .leading) {
                        Text(verbatim: "Preview \(row)")
                        Text(verbatim: "Routine").font(.caption)
                        Text(verbatim: "Details").font(.caption)
                    }
                }
            }
                .listStyle(.sidebar)
                .background(SidebarSelectionScroller(selection: nil, suppress: false, rowHeights: rowHeights))
                .frame(width: 260, height: 400)
        }
    }

    func testAHeightChangeRepairsRowsLeftOverlapping() throws {
        let rowHeights = SidebarRowHeights()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 260, height: 400),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        window.contentView = NSHostingView(rootView: Sidebar(rowHeights: rowHeights))
        window.layoutIfNeeded()
        spin(0.5)
        let table = try XCTUnwrap(Self.table(in: XCTUnwrap(window.contentView)))

        try misplaceRows(in: table)
        spin(1)
        XCTAssertGreaterThan(overlap(in: table), 1, "the table does not repair itself")

        rowHeights.changed()
        spin(0.1)
        XCTAssertLessThan(overlap(in: table), 0.5)

        // Misplaced again after the first pass: the second one repairs it.
        try misplaceRows(in: table)
        spin(1)
        XCTAssertLessThan(overlap(in: table), 0.5)
    }

    private func misplaceRows(in table: NSTableView) throws {
        for row in 3..<table.numberOfRows {
            try XCTUnwrap(table.rowView(atRow: row, makeIfNecessary: false)).frame.origin.y -= 15
        }
    }

    private func overlap(in table: NSTableView) -> CGFloat {
        let frames = (0..<table.numberOfRows).compactMap { table.rowView(atRow: $0, makeIfNecessary: false)?.frame }
        return zip(frames, frames.dropFirst()).map { $0.maxY - $1.minY }.max() ?? 0
    }

    private func spin(_ seconds: TimeInterval) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
    }

    private static func table(in view: NSView) -> NSTableView? {
        if let table = view as? NSTableView { return table }
        return view.subviews.lazy.compactMap { Self.table(in: $0) }.first
    }
}
