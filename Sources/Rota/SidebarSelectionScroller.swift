import AppKit
import SwiftUI

/// Tells the sidebar's table that a row's content changed height.
@MainActor final class SidebarRowHeights {
    var handler: (() -> Void)?

    func changed() { handler?() }
}

/// NSTableView scrolls an unmeasured row by its estimated height first; observing its selection
/// notifications keeps tall rows and programmatic jumps (`Show Routine`) inside the visible viewport.
/// It also puts the visible rows back in place when a row's height changes (docs/architecture.md).
struct SidebarSelectionScroller: NSViewRepresentable {
    let selection: SidebarItem?
    let suppress: Bool
    let rowHeights: SidebarRowHeights

    func makeNSView(context: Context) -> ProbeView {
        let view = ProbeView()
        rowHeights.handler = { [weak view] in view?.scheduleTiling() }
        view.suppress = suppress
        view.setAccessibilityElement(false)
        return view
    }

    func updateNSView(_ view: ProbeView, context: Context) {
        view.suppress = suppress
        view.attachIfNeeded()
    }

    static func dismantleNSView(_ view: ProbeView, coordinator: ()) {
        view.detach()
    }

    final class ProbeView: NSView {
        var suppress = false
        private var ready = false
        private var tilingPending = false
        private weak var outline: NSTableView?

        deinit { NotificationCenter.default.removeObserver(self) }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            DispatchQueue.main.async { [weak self] in
                self?.attachIfNeeded()
                self?.ready = true
            }
        }

        func attachIfNeeded() {
            guard window != nil else { return }
            if let current = outline, current.window === window { return }
            detach()
            guard let found = Self.findOutline(from: self) else { return }
            outline = found
            NotificationCenter.default.addObserver(
                self, selector: #selector(outlineSelectionChanged),
                name: NSOutlineView.selectionDidChangeNotification, object: found
            )
        }

        func detach() {
            NotificationCenter.default.removeObserver(
                self, name: NSOutlineView.selectionDidChangeNotification, object: nil
            )
            outline = nil
        }

        /// Once right away, and once more after the table's own pass, which can misplace the rows later.
        func scheduleTiling() {
            guard !tilingPending else { return }
            tilingPending = true
            DispatchQueue.main.async { [weak self] in self?.tileVisibleRows() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
                self?.tilingPending = false
                self?.tileVisibleRows()
            }
        }

        private func tileVisibleRows() {
            guard let outline else { return }
            let range = outline.rows(in: outline.visibleRect)
            let rows = IndexSet(integersIn: range.location..<NSMaxRange(range))
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0
                Self.remeasure(rows, in: outline)
                // The table moves no row when the heights it noted are unchanged, so put each one in its place.
                for row in rows {
                    outline.rowView(atRow: row, makeIfNecessary: false)?.frame = outline.rect(ofRow: row)
                }
            }
        }

        /// Lays out the rows' current content first, so the table reads their new heights.
        private static func remeasure(_ rows: IndexSet, in outline: NSTableView) {
            for row in rows { outline.rowView(atRow: row, makeIfNecessary: true)?.layoutSubtreeIfNeeded() }
            outline.noteHeightOfRows(withIndexesChanged: rows)
            outline.layoutSubtreeIfNeeded()
        }

        @objc private func outlineSelectionChanged(_ notification: Notification) {
            scheduleReveal()
        }

        private func scheduleReveal() {
            guard ready, !suppress else { return }
            DispatchQueue.main.async { [weak self] in self?.revealSelectedRow() }
        }

        private func revealSelectedRow() {
            guard !suppress, let window, let outline else { return }
            window.layoutIfNeeded()
            let row = outline.selectedRow
            guard row >= 0 else { return }
            Self.remeasure(IndexSet(integer: row), in: outline)
            outline.scrollRowToVisible(row)
            guard let scroll = outline.enclosingScrollView else { return }
            let rowRect = outline.rect(ofRow: row)
            let visible = scroll.documentVisibleRect
            if rowRect.maxY > visible.maxY {
                scroll.contentView.scroll(to: NSPoint(x: visible.minX, y: rowRect.maxY - visible.height))
                scroll.reflectScrolledClipView(scroll.contentView)
            } else if rowRect.minY < visible.minY {
                scroll.contentView.scroll(to: NSPoint(x: visible.minX, y: rowRect.minY))
                scroll.reflectScrolledClipView(scroll.contentView)
            }
        }

        private static func findOutline(from probe: NSView) -> NSTableView? {
            var scope: NSView = probe
            while let parent = scope.superview, !(parent is NSSplitView) {
                scope = parent
            }
            return searchOutline(in: scope)
        }

        private static func searchOutline(in view: NSView) -> NSTableView? {
            if let table = view as? NSTableView,
               table.accessibilityIdentifier() == "routineSidebar" || table is NSOutlineView {
                return table
            }
            for subview in view.subviews {
                if let found = searchOutline(in: subview) { return found }
            }
            return nil
        }
    }
}
