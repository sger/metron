import AppKit
import MetronKit
import SwiftUI

/// The process grid: a view-based `NSOutlineView`, because SwiftUI's `Table`
/// can't redraw ~650 rows × 13 columns every second without stutter.
///
/// The model arranges the rows (scope, filter, tree, sort); this view only
/// shows them. Each tick turns the old shape into the new one with
/// insert/remove/move edits (`outlineChanges`), so rows that only changed
/// place keep their views, then rewrites the visible cells' numbers.
struct ProcessGridView: NSViewRepresentable {
    let arrangement: ProcessArrangement
    let version: Int
    let layout: ProcessLayout
    /// While filtering, every match is revealed, even under collapsed rows.
    let filtering: Bool
    let sort: ProcessColumn
    let ascending: Bool
    let onSort: (ProcessColumn, Bool) -> Void
    let onSelect: (Int32?) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.parent = self
        return context.coordinator.makeScrollView()
    }

    func updateNSView(_ view: NSScrollView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.update()
    }

    /// Identity for one row. The outline view tracks expansion and selection
    /// by object, so a pid keeps the same item for as long as it lives.
    final class PidItem: NSObject {
        let pid: Int32
        init(_ pid: Int32) { self.pid = pid }
    }

    @MainActor
    final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate, NSMenuDelegate {
        var parent: ProcessGridView?

        private weak var outline: NSOutlineView?
        private var arrangement = ProcessArrangement()
        private var shownVersion = -1
        private var shownLayout: ProcessLayout?
        private var items: [Int32: PidItem] = [:]
        private var collapsed: Set<Int32> = []
        private var selectedPid: Int32?
        /// Set while the grid changes itself, so its own expand, select and
        /// sort notifications aren't taken for the user's.
        private var isUpdating = false

        // MARK: Setup

        func makeScrollView() -> NSScrollView {
            let outline = NSOutlineView()
            outline.style = .fullWidth
            outline.usesAlternatingRowBackgroundColors = true
            outline.rowHeight = 18
            outline.intercellSpacing = NSSize(width: 6, height: 0)
            outline.allowsMultipleSelection = false
            outline.allowsColumnReordering = true
            outline.allowsColumnResizing = true
            outline.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
            outline.indentationPerLevel = 14
            outline.autoresizesOutlineColumn = false

            for column in ProcessColumn.allCases {
                let c = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(column.rawValue))
                c.title = column.title
                c.width = Self.width(column)
                c.minWidth = 36
                c.headerCell.alignment = column.isNumeric ? .right : .left
                c.sortDescriptorPrototype = NSSortDescriptor(
                    key: column.rawValue, ascending: column.defaultAscending
                )
                outline.addTableColumn(c)
            }
            outline.outlineTableColumn = outline.tableColumns.first
            outline.headerView?.menu = headerMenu()
            outline.dataSource = self
            outline.delegate = self
            // Restores widths, order and hidden columns from the last launch.
            outline.autosaveName = "ProcessGrid"
            outline.autosaveTableColumns = true

            if let parent {
                isUpdating = true
                outline.sortDescriptors = [Self.descriptor(parent.sort, parent.ascending)]
                isUpdating = false
            }

            let scroll = NSScrollView()
            scroll.documentView = outline
            scroll.hasVerticalScroller = true
            scroll.hasHorizontalScroller = true
            scroll.autohidesScrollers = true
            self.outline = outline
            return scroll
        }

        private static func width(_ column: ProcessColumn) -> CGFloat {
            switch column {
            case .name: 240
            case .user: 110
            case .cpuTime, .diskIO: 84
            case .footprint: 80
            case .energy: 72
            case .pid, .threads, .cpu, .cpuAvg, .wakeups, .demoted: 64
            case .nice: 44
            }
        }

        private static func descriptor(_ column: ProcessColumn, _ ascending: Bool) -> NSSortDescriptor {
            NSSortDescriptor(key: column.rawValue, ascending: ascending)
        }

        // MARK: Update

        /// Above this many edits, one reload is cheaper than replaying them.
        private static let maxChanges = 400

        func update() {
            guard let parent, let outline else { return }
            guard parent.version != shownVersion || parent.layout != shownLayout else { return }

            let (_, duration) = Perf.timed("outline") {
                let first = shownLayout == nil
                let layoutChanged = parent.layout != shownLayout
                let old = arrangement
                arrangement = parent.arrangement
                shownVersion = parent.version
                shownLayout = parent.layout

                let wanted = Self.descriptor(parent.sort, parent.ascending)
                if outline.sortDescriptors.first != wanted {
                    isUpdating = true
                    outline.sortDescriptors = [wanted]
                    isUpdating = false
                }

                isUpdating = true
                defer { isUpdating = false }
                if first || layoutChanged {
                    outline.reloadData()
                } else if old.shape != arrangement.shape {
                    let changes = outlineChanges(
                        from: old.shape, to: arrangement.shape, opaque: unexpanded(old.shape, in: outline)
                    )
                    if changes.count > Self.maxChanges {
                        outline.reloadData()
                    } else {
                        apply(changes, to: outline)
                    }
                }
                expand(outline, revealAll: parent.filtering)
                restoreSelection(outline)
                // Moved rows keep their cells, so every visible cell gets
                // this tick's numbers.
                refreshVisibleCells(outline)
            }
            PerfStats.shared.record("outline", duration)
        }

        /// Replays the edits so rows move instead of being rebuilt. Moves are
        /// not animated: rows reorder every second, and sliding them would
        /// keep the window redrawing.
        private func apply(_ changes: [OutlineChange], to outline: NSOutlineView) {
            NSAnimationContext.beginGrouping()
            NSAnimationContext.current.duration = 0
            NSAnimationContext.current.allowsImplicitAnimation = false
            defer { NSAnimationContext.endGrouping() }
            outline.beginUpdates()
            for change in changes {
                switch change {
                case let .remove(parent, index):
                    outline.removeItems(at: [index], inParent: parent.map(item), withAnimation: [])
                case let .insert(parent, index, _):
                    outline.insertItems(at: [index], inParent: parent.map(item), withAnimation: [])
                case let .move(parent, from, to):
                    let parentItem = parent.map(item)
                    outline.moveItem(at: from, inParent: parentItem, to: to, inParent: parentItem)
                }
            }
            outline.endUpdates()
            items = items.filter { arrangement.rows[$0.key] != nil }
            collapsed.formIntersection(arrangement.rows.keys)
        }

        /// Shown items that aren't expanded, leaves included. Their children
        /// are never edited in place (the outline view may hold a stale copy);
        /// the diff replaces them instead.
        private func unexpanded(_ shape: ProcessArrangement.Shape, in outline: NSOutlineView) -> Set<Int32> {
            var result = Set<Int32>()
            func visit(_ pid: Int32) {
                if let item = items[pid], outline.isItemExpanded(item) {
                    shape.children[pid]?.forEach(visit)
                } else {
                    result.insert(pid)
                }
            }
            shape.roots.forEach(visit)
            return result
        }

        /// Expands every parent the user hasn't collapsed (all of them while
        /// filtering). New items arrive collapsed.
        private func expand(_ outline: NSOutlineView, revealAll: Bool) {
            func visit(_ pid: Int32) {
                let children = arrangement.children(of: pid)
                guard !children.isEmpty, revealAll || !collapsed.contains(pid) else { return }
                let item = item(pid)
                if !outline.isItemExpanded(item) { outline.expandItem(item) }
                children.forEach(visit)
            }
            arrangement.roots.forEach(visit)
        }

        private func restoreSelection(_ outline: NSOutlineView) {
            guard let pid = selectedPid else { return }
            if let item = items[pid], case let row = outline.row(forItem: item), row >= 0 {
                if outline.selectedRow != row {
                    outline.selectRowIndexes([row], byExtendingSelection: false)
                }
            } else {
                // The selected process exited or is filtered out.
                outline.deselectAll(nil)
                selectedPid = nil
                Task { @MainActor [weak self] in self?.parent?.onSelect(nil) }
            }
        }

        /// Rewrites the cells on screen with the current numbers.
        private func refreshVisibleCells(_ outline: NSOutlineView) {
            let rows = outline.rows(in: outline.visibleRect)
            let columns = outline.tableColumns
            for row in rows.lowerBound..<rows.upperBound {
                guard let item = outline.item(atRow: row) as? PidItem else { continue }
                for (index, tableColumn) in columns.enumerated() where !tableColumn.isHidden {
                    guard
                        let cell = outline.view(atColumn: index, row: row, makeIfNecessary: false) as? ProcessCell,
                        let column = ProcessColumn(rawValue: tableColumn.identifier.rawValue)
                    else { continue }
                    configure(cell, column, item.pid)
                }
            }
        }

        private func item(_ pid: Int32) -> PidItem {
            if let item = items[pid] { return item }
            let item = PidItem(pid)
            items[pid] = item
            return item
        }

        private func configure(_ cell: ProcessCell, _ column: ProcessColumn, _ pid: Int32) {
            guard let row = arrangement.rows[pid] else { return }
            let dimmed = row.restricted || arrangement.context.contains(pid)
            cell.show(
                ProcessFormat.text(column, row),
                alignment: column.isNumeric ? .right : .left,
                dimmed: dimmed,
                tooltip: ProcessFormat.tooltip(column, row)
            )
        }

        // MARK: Data source

        func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
            guard let item = item as? PidItem else { return arrangement.roots.count }
            return arrangement.children(of: item.pid).count
        }

        func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
            guard let item = item as? PidItem else { return self.item(arrangement.roots[index]) }
            return self.item(arrangement.children(of: item.pid)[index])
        }

        func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
            guard let item = item as? PidItem else { return false }
            return !arrangement.children(of: item.pid).isEmpty
        }

        // MARK: Delegate

        func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
            guard
                let tableColumn,
                let column = ProcessColumn(rawValue: tableColumn.identifier.rawValue),
                let item = item as? PidItem
            else { return nil }
            let id = NSUserInterfaceItemIdentifier("cell." + column.rawValue)
            let cell = outlineView.makeView(withIdentifier: id, owner: nil) as? ProcessCell
                ?? ProcessCell(identifier: id)
            configure(cell, column, item.pid)
            return cell
        }

        func outlineView(_ outlineView: NSOutlineView, sortDescriptorsDidChange oldDescriptors: [NSSortDescriptor]) {
            guard
                !isUpdating,
                let descriptor = outlineView.sortDescriptors.first,
                let column = descriptor.key.flatMap(ProcessColumn.init)
            else { return }
            parent?.onSort(column, descriptor.ascending)
        }

        func outlineViewSelectionDidChange(_ notification: Notification) {
            guard !isUpdating, let outline else { return }
            let pid = (outline.item(atRow: outline.selectedRow) as? PidItem)?.pid
            selectedPid = pid
            parent?.onSelect(pid)
        }

        func outlineViewItemDidExpand(_ notification: Notification) {
            guard !isUpdating, let item = notification.userInfo?["NSObject"] as? PidItem else { return }
            collapsed.remove(item.pid)
        }

        func outlineViewItemDidCollapse(_ notification: Notification) {
            guard !isUpdating, let item = notification.userInfo?["NSObject"] as? PidItem else { return }
            collapsed.insert(item.pid)
        }

        // MARK: Header menu (show and hide columns)

        private func headerMenu() -> NSMenu {
            let menu = NSMenu()
            menu.delegate = self
            for column in ProcessColumn.allCases where column != .name {
                let item = NSMenuItem(title: column.title, action: #selector(toggleColumn(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = column.rawValue
                menu.addItem(item)
            }
            return menu
        }

        func menuNeedsUpdate(_ menu: NSMenu) {
            for item in menu.items {
                guard let raw = item.representedObject as? String else { continue }
                let hidden = outline?.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(raw))?.isHidden ?? true
                item.state = hidden ? .off : .on
            }
        }

        @objc private func toggleColumn(_ sender: NSMenuItem) {
            guard
                let raw = sender.representedObject as? String,
                let column = outline?.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(raw))
            else { return }
            column.isHidden.toggle()
        }
    }
}

/// One cell: a single label laid out by frame (no Auto Layout), since a
/// tick can bring a few dozen rows into view.
final class ProcessCell: NSTableCellView {
    private static let font = NSFont.monospacedDigitSystemFont(
        ofSize: NSFont.smallSystemFontSize, weight: .regular
    )
    private static let lineHeight = ceil(font.ascender - font.descender + font.leading) + 1

    private let label = NSTextField(labelWithString: "")

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        label.font = Self.font
        label.lineBreakMode = .byTruncatingTail
        label.cell?.truncatesLastVisibleLine = true
        addSubview(label)
        textField = label
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override func layout() {
        super.layout()
        let h = Self.lineHeight
        label.frame = NSRect(x: 2, y: ((bounds.height - h) / 2).rounded(), width: max(0, bounds.width - 4), height: h)
    }

    func show(_ text: String, alignment: NSTextAlignment, dimmed: Bool, tooltip: String?) {
        if label.stringValue != text { label.stringValue = text }
        if label.alignment != alignment { label.alignment = alignment }
        let color: NSColor = dimmed ? .secondaryLabelColor : .labelColor
        if label.textColor != color { label.textColor = color }
        if toolTip != tooltip { toolTip = tooltip }
    }
}
