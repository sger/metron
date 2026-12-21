import AppKit
import MetronKit
import SwiftUI
import UniformTypeIdentifiers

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
    let sort: ProcessColumn
    let ascending: Bool
    /// The model's selection; set from outside (the inspector's parent
    /// chain), the grid selects and reveals that row.
    let selectedPid: Int32?
    /// The fastest tier's name, once known.
    let topTier: String?
    /// Tint new and exited processes.
    let highlights: Bool
    /// Pids to tint as new.
    let fresh: Set<Int32>
    /// Shade cells by how much the process uses.
    let shades: Bool
    /// The figures above the columns' names.
    let columnTotals: [ProcessColumn: ColumnTotal]
    /// A process's CPU over the last 60 s, for the sparkline column.
    let history: ([ProcessRow]) -> [ProcessPoint]
    /// False on Macs without exactly two tiers, where the column is hidden.
    let canSplitByTier: Bool
    let onSort: (ProcessColumn, Bool) -> Void
    let onSelect: (Int32?) -> Void
    /// Pin or unpin every process with this name.
    let onTogglePin: (String) -> Void
    /// Double-click on a row.
    let onActivate: (Int32) -> Void
    /// Rows of the tree that are closed when the list appears. After that
    /// the list says which ones are.
    var collapsed: Set<Int32> = []
    var onCollapse: (Set<Int32>) -> Void = { _ in }
    /// The columns that are visible now.
    var onColumns: (Set<ProcessColumn>) -> Void = { _ in }
    /// Space: hold the order, or let go of it.
    var onHold: () -> Void = {}
    /// Quit or force quit, after asking.
    var onQuit: (Int32, _ force: Bool) -> Void = { _, _ in }
    /// Pause or resume.
    var onPause: (Int32, _ pauses: Bool) -> Void = { _, _ in }
    /// Turn Background Mode on or off.
    var onBackground: (Int32, _ on: Bool) -> Void = { _, _ in }
    /// Draw a row's processes in the Timeline.
    var onTimeline: (Int32) -> Void = { _ in }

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
    /// by object, so a pid keeps the same item for as long as it lives. After
    /// that another process may take the item over (`handovers`).
    final class PidItem: NSObject {
        fileprivate(set) var pid: Int32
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
        /// Rows of the tree the user closed.
        private var collapsed: Set<Int32> = [] {
            didSet {
                guard collapsed != oldValue else { return }
                // After the outline view has finished closing the row.
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    parent?.onCollapse(collapsed)
                }
            }
        }
        /// Apps the user opened; they start closed.
        private var opened: Set<Int32> = []
        private var selectedPid: Int32?
        private var shownTopTier: String?
        private var widths = ColumnWidths(
            defaults: Dictionary(uniqueKeysWithValues: ProcessColumn.allCases.map {
                ($0, Double(Coordinator.width($0)))
            }),
            chosen: Coordinator.savedWidths
        )
        private var stretch = 1.0
        /// The selection is to be scrolled to as soon as the list has a size.
        private var scrollsToSelection = false
        /// Set while the grid changes itself, so its own expand, select and
        /// sort notifications aren't taken for the user's.
        private var isUpdating = false

        // MARK: Setup

        func makeScrollView() -> NSScrollView {
            collapsed = parent?.collapsed ?? []
            let outline = GridOutlineView()
            outline.onSpace = { [weak self] in self?.parent?.onHold() }
            outline.style = .fullWidth
            outline.rowHeight = 24
            // Shaded cells touch each other; the room between the columns is
            // part of them.
            outline.intercellSpacing = .zero
            outline.allowsMultipleSelection = false
            outline.allowsColumnReordering = true
            outline.allowsColumnResizing = true
            outline.columnAutoresizingStyle = .noColumnAutoresizing // see `fitColumns`
            outline.indentationPerLevel = 14
            outline.autoresizesOutlineColumn = false

            for column in ProcessColumn.allCases {
                let c = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(column.rawValue))
                let header = TotalHeaderCell()
                (header.column, header.tableColumn) = (column, c)
                c.headerCell = header
                c.title = column.title(topTier: parent?.topTier)
                header.help = column.help(topTier: parent?.topTier)
                c.minWidth = (ColumnWidths.minimum[column] ?? ColumnWidths.defaultMinimum) + CellMetrics.gap
                c.maxWidth = 1000
                c.width = Self.width(column) + CellMetrics.gap
                c.headerCell.alignment = column.isNumeric ? .right : .left
                if column.isSortable {
                    c.sortDescriptorPrototype = NSSortDescriptor(
                        key: column.rawValue, ascending: column.defaultAscending
                    )
                }
                outline.addTableColumn(c)
            }
            outline.outlineTableColumn = outline.tableColumns.first
            outline.headerView = TotalsHeaderView(frame: NSRect(x: 0, y: 0, width: 0, height: TotalsHeaderView.height))
            outline.headerView?.menu = headerMenu()
            outline.menu = rowMenu()
            outline.dataSource = self
            outline.delegate = self
            outline.target = self
            outline.doubleAction = #selector(activateRow(_:))
            restoreColumns(outline)
            showTopTier(outline)
            reportColumns()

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
            scroll.contentView.postsFrameChangedNotifications = true
            NotificationCenter.default.addObserver(
                self, selector: #selector(fitColumns), name: NSView.frameDidChangeNotification, object: scroll.contentView
            )
            return scroll
        }

        /// v3: the tier and QoS columns; an older layout doesn't place them.
        private static let autosaveName = "ProcessGrid.v3"
        private static let knownKey = "ProcessGrid.knownColumns"
        /// Columns that joined after v3's layouts were first saved.
        private static let laterColumns: [ProcessColumn] = [.gpu, .neural, .network]

        /// Order and hidden columns from the last launch (widths are replaced
        /// by `fitColumns`), or the essential ones the first time. A saved
        /// layout stays as it is: columns it doesn't know start hidden.
        private func restoreColumns(_ outline: NSOutlineView) {
            let defaults = UserDefaults.standard
            let isSaved = defaults.object(forKey: "NSTableView Columns v3 \(Self.autosaveName)") != nil
            let known = Set((defaults.stringArray(forKey: Self.knownKey) ?? []).compactMap(ProcessColumn.init))
            let new = Self.laterColumns.filter { !known.contains($0) }
            if !isSaved { show(.essential, in: outline) }
            outline.autosaveName = Self.autosaveName
            outline.autosaveTableColumns = true
            if isSaved {
                for column in new { tableColumn(column, in: outline)?.isHidden = true }
            }
            defaults.set(ProcessColumn.allCases.map(\.rawValue), forKey: Self.knownKey)
        }

        private func tableColumn(_ column: ProcessColumn, in outline: NSOutlineView) -> NSTableColumn? {
            outline.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(column.rawValue))
        }

        private func show(_ preset: ColumnPreset, in outline: NSOutlineView) {
            for column in ProcessColumn.allCases {
                let isShown = preset.columns.contains(column)
                    && (column != .topTier || parent?.canSplitByTier != false)
                tableColumn(column, in: outline)?.isHidden = !isShown
            }
        }

        private func visibleColumns(_ outline: NSOutlineView) -> Set<ProcessColumn> {
            Set(outline.tableColumns.lazy.filter { !$0.isHidden }
                .compactMap { ProcessColumn(rawValue: $0.identifier.rawValue) })
        }

        private func reportColumns() {
            Task { @MainActor [weak self] in
                guard let self, let outline else { return }
                parent?.onColumns(visibleColumns(outline))
            }
        }

        private static let widthsKey = "ProcessGrid.widths"
        private static var savedWidths: [ProcessColumn: Double] {
            let saved = UserDefaults.standard.dictionary(forKey: widthsKey) as? [String: Double] ?? [:]
            return Dictionary(uniqueKeysWithValues: saved.compactMap { name, width in
                ProcessColumn(rawValue: name).map { ($0, width) }
            })
        }

        /// Sets every column's width for the room there is, but never while
        /// the user drags one.
        @objc private func fitColumns() {
            if scrollsToSelection, let outline, let clip = outline.enclosingScrollView?.contentView,
               clip.bounds.height > outline.rowHeight {
                scrollsToSelection = false
                if outline.selectedRow >= 0 { outline.scrollRowToVisible(outline.selectedRow) }
            }
            guard
                let outline, let clip = outline.enclosingScrollView?.contentView,
                (outline.headerView?.resizedColumn ?? -1) < 0
            else { return }
            let shown = outline.tableColumns.filter { !$0.isHidden }
                .compactMap { ProcessColumn(rawValue: $0.identifier.rawValue) }
            stretch = widths.stretch(
                shown, spacing: CellMetrics.gap, available: clip.bounds.width
            )
            for c in outline.tableColumns {
                guard let column = ProcessColumn(rawValue: c.identifier.rawValue) else { continue }
                let width = widths.width(column, stretch: stretch) + CellMetrics.gap
                if c.width != width { c.width = width }
            }
        }

        /// Keeps the width of a column the user is dragging.
        func outlineViewColumnDidResize(_ notification: Notification) {
            guard
                let outline, let index = outline.headerView?.resizedColumn, index >= 0,
                let c = notification.userInfo?["NSTableColumn"] as? NSTableColumn,
                c === outline.tableColumns[index], let column = ProcessColumn(rawValue: c.identifier.rawValue)
            else { return }
            widths.choose(c.width - CellMetrics.gap, for: column, stretch: stretch)
            let chosen = Dictionary(uniqueKeysWithValues: widths.chosen.map { ($0.key.rawValue, $0.value) })
            UserDefaults.standard.set(chosen, forKey: Self.widthsKey)
        }

        private static func width(_ column: ProcessColumn) -> CGFloat {
            switch column {
            case .name: 240
            case .user: 110
            case .cpuTime, .diskIO, .network: 88
            case .footprint, .neural: 80
            case .energy: 72
            case .qos: 78
            case .topTier: 72
            case .history: 90
            case .cpuAvg: 78 // the title and the sort arrow
            case .pid, .status, .threads, .cpu, .gpu, .wakeups, .demoted: 64
            case .nice: 44
            }
        }

        /// Names the tier column once the first snapshot says what the tier is
        /// called, and hides it on Macs where CPU can't be split by tier.
        private func showTopTier(_ outline: NSOutlineView) {
            let id = NSUserInterfaceItemIdentifier(ProcessColumn.topTier.rawValue)
            guard let column = outline.tableColumn(withIdentifier: id) else { return }
            shownTopTier = parent?.topTier
            column.title = ProcessColumn.topTier.title(topTier: shownTopTier)
            (column.headerCell as? TotalHeaderCell)?.help = ProcessColumn.topTier.help(topTier: shownTopTier)
            if parent?.canSplitByTier == false { column.isHidden = true }
            fitColumns()
        }

        @objc private func activateRow(_ sender: NSOutlineView) {
            let row = sender.clickedRow
            guard row >= 0, let item = sender.item(atRow: row) as? PidItem else { return }
            parent?.onActivate(item.pid)
        }

        private static func descriptor(_ column: ProcessColumn, _ ascending: Bool) -> NSSortDescriptor {
            NSSortDescriptor(key: column.rawValue, ascending: ascending)
        }

        // MARK: Update

        /// Above this many edits, one reload is cheaper than replaying them.
        private static let maxChanges = 400

        func update() {
            guard let parent, let outline else { return }
            if parent.topTier != shownTopTier { showTopTier(outline) }
            (outline.headerView as? TotalsHeaderView)?.show(parent.columnTotals)
            if parent.version != shownVersion || parent.layout != shownLayout {
                updateRows(outline, parent)
            }
            if parent.selectedPid != selectedPid {
                reveal(parent.selectedPid, in: outline)
            }
        }

        private func updateRows(_ outline: NSOutlineView, _ parent: ProcessGridView) {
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
                    let shown = handOver(from: old.shape)
                    let changes = outlineChanges(
                        from: shown, to: arrangement.shape, opaque: unexpanded(shown, in: outline)
                    )
                    if changes.count > Self.maxChanges {
                        outline.reloadData()
                    } else {
                        apply(changes, to: outline)
                    }
                }
                expand(outline)
                restoreSelection(outline)
                // Moved rows keep their cells, so every visible cell gets
                // this tick's numbers.
                refreshVisibleCells(outline)
            }
            PerfStats.shared.record("outline", duration)
        }

        /// Gives rows of processes that are gone to new ones, and returns what
        /// the outline view then shows.
        private func handOver(from old: ProcessArrangement.Shape) -> ProcessArrangement.Shape {
            // The selection stays with its process, so its row isn't given away.
            let pids = handovers(from: old, to: arrangement.shape, except: selectedPid.map { [$0] } ?? [])
            for (gone, new) in pids {
                let item = item(gone)
                items[gone] = nil
                item.pid = new
                items[new] = item
            }
            return old.handingOver(pids)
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
            let live = collapsed.intersection(arrangement.rows.keys)
            if live != collapsed { collapsed = live }
            opened.formIntersection(arrangement.rows.keys)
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

        /// Parents are open unless the user closed them, apps closed unless
        /// the user opened them. While filtering everything is open, except
        /// an app that matches as a whole.
        private func isOpen(_ pid: Int32) -> Bool {
            if let group = arrangement.groups[pid] {
                return opened.contains(pid) || (arrangement.isFiltered && !group.isWhole)
            }
            return arrangement.isFiltered || !collapsed.contains(pid)
        }

        /// Opens and closes rows as `isOpen` says. New items arrive closed.
        private func expand(_ outline: NSOutlineView) {
            func visit(_ pid: Int32) {
                let children = arrangement.children(of: pid)
                guard !children.isEmpty else { return }
                let item = item(pid)
                guard isOpen(pid) else {
                    if outline.isItemExpanded(item) { outline.collapseItem(item) }
                    return
                }
                if !outline.isItemExpanded(item) { outline.expandItem(item) }
                children.forEach(visit)
            }
            arrangement.roots.forEach(visit)
        }

        /// Selects `pid` for the model, expanding its ancestors and scrolling
        /// to it. A pid the grid doesn't show hands the grid's selection back.
        private func reveal(_ pid: Int32?, in outline: NSOutlineView) {
            isUpdating = true
            defer { isUpdating = false }
            guard let pid else {
                outline.deselectAll(nil)
                selectedPid = nil
                return
            }
            var parentOf: [Int32: Int32] = [:]
            for (p, children) in arrangement.shape.children {
                for c in children { parentOf[c] = p }
            }
            guard arrangement.rows[pid] != nil, parentOf[pid] != nil || arrangement.roots.contains(pid) else {
                let current = selectedPid
                Task { @MainActor [weak self] in self?.parent?.onSelect(current) }
                return
            }
            var ancestors: [Int32] = []
            var cur = parentOf[pid]
            while let c = cur {
                ancestors.append(c)
                cur = parentOf[c]
            }
            for a in ancestors.reversed() {
                if a < 0 { opened.insert(a) } else { collapsed.remove(a) }
                outline.expandItem(item(a))
            }
            let row = outline.row(forItem: item(pid))
            guard row >= 0 else { return }
            outline.selectRowIndexes([row], byExtendingSelection: false)
            selectedPid = pid
            // Before the list has its size, this would scroll the first rows
            // out of sight for nothing.
            if (outline.enclosingScrollView?.contentView.bounds.height ?? 0) > outline.rowHeight {
                outline.scrollRowToVisible(row)
            } else {
                scrollsToSelection = true
            }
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
                (outline.rowView(atRow: row, makeIfNecessary: false) as? ProcessRowView)?.tint = tint(item.pid)
                for (index, tableColumn) in columns.enumerated() where !tableColumn.isHidden {
                    let view = outline.view(atColumn: index, row: row, makeIfNecessary: false)
                    if let cell = view as? SparklineCell {
                        configure(cell, item.pid)
                    } else if let cell = view as? ProcessCell,
                              let column = ProcessColumn(rawValue: tableColumn.identifier.rawValue) {
                        configure(cell, column, item.pid)
                    }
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
            guard let row = arrangement.shown(pid) else { return }
            let exited = arrangement.exited.contains(pid)
            let dimmed = row.restricted || exited || arrangement.context.contains(pid)
            let title = column == .name ? arrangement.title(of: pid) : nil
            let text = title?.name ?? (exited && column == .status ? "Exited" : text(column, row))
            cell.show(
                text,
                title: title,
                alignment: column.isNumeric ? .right : .left,
                dimmed: dimmed || column.isNumeric && ProcessFormat.isNothing(text),
                tooltip: tooltip(column, row),
                pinned: column == .name && arrangement.pinned.contains(pid),
                icon: column == .name ? ProcessIcons.icon(forPath: row.path) : nil
            )
            // Dimmed text on a shade is hard to read, and a green row is
            // about being new.
            let isPlain = !dimmed && parent?.shades == true && parent?.fresh.contains(pid) == false
            cell.shade = isPlain ? Shade.of(column, row) : 0
        }

        private func text(_ column: ProcessColumn, _ row: ProcessRow) -> String {
            switch column {
            // An app has no pid, and no single value for these.
            case .pid where row.pid < 0, .qos where row.pid < 0, .nice where row.pid < 0, .demoted where row.pid < 0: ""
            default: ProcessFormat.text(column, row)
            }
        }

        private func tooltip(_ column: ProcessColumn, _ row: ProcessRow) -> String? {
            switch column {
            case .name: nameTooltip(row)
            case .footprint, .cpu: arrangement.totalsNote(for: row.pid)
            default: ProcessFormat.tooltip(column, row)
            }
        }

        private func configure(_ cell: SparklineCell, _ pid: Int32) {
            cell.show(parent?.history(arrangement.processes(in: pid)) ?? [])
        }

        /// Green for a process that just started, red for one that just exited.
        private func tint(_ pid: Int32) -> NSColor? {
            guard let parent, parent.highlights else { return nil }
            if arrangement.exited.contains(pid) { return .systemRed }
            return parent.fresh.contains(pid) ? .systemGreen : nil
        }

        /// The path, what is added up, and why the row is restricted, if it is.
        private func nameTooltip(_ row: ProcessRow) -> String? {
            let restricted = row.pid < 0 ? nil : ProcessFormat.tooltip(.name, row)
            let parts = [row.path, arrangement.totalsNote(for: row.pid), restricted].compactMap(\.self)
            return parts.isEmpty ? nil : parts.joined(separator: "\n")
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

        func outlineView(_ outlineView: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? {
            let id = NSUserInterfaceItemIdentifier("row")
            let view = outlineView.makeView(withIdentifier: id, owner: nil) as? ProcessRowView ?? ProcessRowView()
            view.identifier = id
            view.tint = (item as? PidItem).flatMap { tint($0.pid) }
            return view
        }

        func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
            guard
                let tableColumn,
                let column = ProcessColumn(rawValue: tableColumn.identifier.rawValue),
                let item = item as? PidItem
            else { return nil }
            let id = NSUserInterfaceItemIdentifier("cell." + column.rawValue)
            if column == .history {
                let cell = outlineView.makeView(withIdentifier: id, owner: nil) as? SparklineCell
                    ?? SparklineCell(identifier: id)
                configure(cell, item.pid)
                return cell
            }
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
            if item.pid < 0 { opened.insert(item.pid) } else { collapsed.remove(item.pid) }
        }

        func outlineViewItemDidCollapse(_ notification: Notification) {
            guard !isUpdating, let item = notification.userInfo?["NSObject"] as? PidItem else { return }
            if item.pid < 0 { opened.remove(item.pid) } else { collapsed.insert(item.pid) }
        }

        // MARK: Row menu (pin, inspect, reveal, copy, quit)

        private func rowMenu() -> NSMenu {
            let menu = NSMenu()
            menu.delegate = self
            return menu
        }

        private func fillRowMenu(_ menu: NSMenu, _ pid: Int32, _ row: ProcessRow) {
            func add(_ title: String, _ action: Selector, _ object: Any?, to menu: NSMenu) {
                let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
                item.target = self
                item.representedObject = object
                if object == nil { item.action = nil }
                menu.addItem(item)
            }
            let pinned = arrangement.pinned.contains(pid)
            add(pinned ? "Unpin “\(row.name)”" : "Pin “\(row.name)”", #selector(togglePin(_:)), row.name, to: menu)
            add("Show in Inspector", #selector(inspect(_:)), NSNumber(value: pid), to: menu)
            add("Show in Timeline", #selector(showInTimeline(_:)), NSNumber(value: pid), to: menu)
            menu.addItem(.separator())
            add("Reveal in Finder", #selector(reveal(_:)), row.path, to: menu)
            let copy = NSMenu()
            add("Name", #selector(copyText(_:)), row.name, to: copy)
            if pid > 0 { add("PID", #selector(copyText(_:)), String(pid), to: copy) }
            add("Path", #selector(copyText(_:)), row.path, to: copy)
            let copyItem = NSMenuItem(title: "Copy", action: nil, keyEquivalent: "")
            copyItem.submenu = copy
            menu.addItem(copyItem)
            menu.addItem(.separator())
            let target = ProcessActions.target(pid, in: arrangement)
            let offer = ProcessActions.offer(target)
            let state = offer.state
            add(state.isPaused ? "Resume" : "Pause", #selector(pause(_:)), NSNumber(value: pid), to: menu)
            menu.items.last?.tag = state.isPaused ? 0 : 1
            menu.items.last?.toolTip = offer.pauseRefusal?.reason ?? ProcessActions.pauseHelp
            if offer.pauseRefusal != nil { menu.items.last?.action = nil }
            add("Background Mode", #selector(background(_:)), NSNumber(value: pid), to: menu)
            menu.items.last?.tag = state.background == .off ? 1 : 0
            menu.items.last?.state = state.background == .off ? .off : .on
            menu.items.last?.toolTip = offer.refusal?.reason
                ?? (state.background == .chosen
                    ? ProcessActions.ownBackgroundHelp : ProcessActions.backgroundHelp(topTier: parent?.topTier))
            if offer.refusal != nil || state.background == .chosen { menu.items.last?.action = nil }
            menu.addItem(.separator())
            for force in [false, true] {
                let item = NSMenuItem(
                    title: force ? "Force Quit…" : "Quit…",
                    action: force ? #selector(forceQuit(_:)) : #selector(quit(_:)), keyEquivalent: ""
                )
                item.target = self
                item.representedObject = NSNumber(value: pid)
                if case .failure(let refusal) = target {
                    item.action = nil
                    item.toolTip = refusal.reason
                }
                menu.addItem(item)
            }
        }

        /// The tag says which way.
        @objc private func pause(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onPause(pid, sender.tag == 1)
        }

        @objc private func background(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onBackground(pid, sender.tag == 1)
        }

        @objc private func quit(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onQuit(pid, false)
        }

        @objc private func forceQuit(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onQuit(pid, true)
        }

        @objc private func togglePin(_ sender: NSMenuItem) {
            guard let name = sender.representedObject as? String else { return }
            parent?.onTogglePin(name)
        }

        @objc private func inspect(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onActivate(pid)
        }

        @objc private func showInTimeline(_ sender: NSMenuItem) {
            guard let pid = (sender.representedObject as? NSNumber)?.int32Value else { return }
            parent?.onTimeline(pid)
        }

        @objc private func reveal(_ sender: NSMenuItem) {
            guard let path = sender.representedObject as? String else { return }
            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
        }

        @objc private func copyText(_ sender: NSMenuItem) {
            guard let text = sender.representedObject as? String else { return }
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        }

        // MARK: Header menu (show and hide columns)

        private func headerMenu() -> NSMenu {
            let menu = NSMenu()
            menu.delegate = self
            for preset in ColumnPreset.allCases {
                let item = NSMenuItem(title: preset.title, action: #selector(showPreset(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = preset
                menu.addItem(item)
            }
            menu.addItem(.separator())
            for column in ProcessColumn.allCases where column != .name {
                let item = NSMenuItem(title: column.title, action: #selector(toggleColumn(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = column.rawValue
                menu.addItem(item)
            }
            return menu
        }

        func menuNeedsUpdate(_ menu: NSMenu) {
            if let outline, menu === outline.menu {
                menu.removeAllItems()
                guard
                    outline.clickedRow >= 0,
                    let pid = (outline.item(atRow: outline.clickedRow) as? PidItem)?.pid,
                    let row = arrangement.rows[pid]
                else { return }
                fillRowMenu(menu, pid, row)
                return
            }
            let visible = outline.map(visibleColumns)
            for item in menu.items {
                if let preset = item.representedObject as? ColumnPreset {
                    item.state = preset.columns == visible ? .on : .off
                }
                guard let raw = item.representedObject as? String else { continue }
                let hidden = outline?.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(raw))?.isHidden ?? true
                item.state = hidden ? .off : .on
                if let column = ProcessColumn(rawValue: raw) { item.title = column.title(topTier: parent?.topTier) }
            }
        }

        @objc private func toggleColumn(_ sender: NSMenuItem) {
            guard
                let raw = sender.representedObject as? String,
                let column = outline?.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(raw))
            else { return }
            column.isHidden.toggle()
            fitColumns()
            reportColumns()
        }

        @objc private func showPreset(_ sender: NSMenuItem) {
            guard let outline, let preset = sender.representedObject as? ColumnPreset else { return }
            show(preset, in: outline)
            fitColumns()
            reportColumns()
        }
    }
}

/// Space holds the order; without this it would only beep.
private final class GridOutlineView: NSOutlineView {
    var onSpace: () -> Void = {}

    override func keyDown(with event: NSEvent) {
        let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
        if event.charactersIgnoringModifiers == " ", modifiers.isEmpty, !event.isARepeat {
            onSpace()
        } else {
            super.keyDown(with: event)
        }
    }
}

/// The header, with room for the totals above the columns' names.
private final class TotalsHeaderView: NSTableHeaderView {
    static let height: CGFloat = 44
    private var totals: [ProcessColumn: ColumnTotal] = [:]

    /// Draws only the columns whose text changed.
    func show(_ new: [ProcessColumn: ColumnTotal]) {
        let old = totals
        totals = new
        guard let tableView else { return }
        for (index, column) in tableView.tableColumns.enumerated() {
            guard
                let kind = ProcessColumn(rawValue: column.identifier.rawValue), old[kind]?.text != new[kind]?.text,
                let cell = column.headerCell as? TotalHeaderCell
            else { continue }
            cell.total = new[kind]?.text
            if !column.isHidden { setNeedsDisplay(headerRect(ofColumn: index)) }
        }
    }

    /// AppKit asks for this whenever columns move, change their width or
    /// disappear. The tooltips are its own, because a column's `headerToolTip`
    /// would have to be set again every tick.
    override func resetCursorRects() {
        super.resetCursorRects()
        removeAllToolTips()
        guard let tableView else { return }
        for (index, column) in tableView.tableColumns.enumerated() where !column.isHidden {
            addToolTip(headerRect(ofColumn: index), owner: self, userData: nil)
        }
    }

    /// What the column shows, and what its total adds up.
    override func view(
        _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?
    ) -> String {
        let index = column(at: point)
        guard
            let tableView, tableView.tableColumns.indices.contains(index),
            let kind = ProcessColumn(rawValue: tableView.tableColumns[index].identifier.rawValue)
        else { return "" }
        let help = (tableView.tableColumns[index].headerCell as? TotalHeaderCell)?.help
        return [help, totals[kind]?.note].compactMap(\.self).joined(separator: "\n")
    }
}

/// The sizes the header and the cells share, so that a column's name, its
/// total and its figures end at the same edge.
enum CellMetrics {
    static let fontSize: CGFloat = 12
    /// From a cell's edge to its text.
    static let inset: CGFloat = 7
    /// The part of a column's width that keeps it apart from the next one.
    /// The widths the user chose are without it.
    static let gap: CGFloat = 6
    /// What a label leaves free before its text.
    static let labelPadding: CGFloat = 2
}

/// A column's name with the sort arrow, and above it the total. It draws
/// everything itself: AppKit's cell ends its text elsewhere than the rows do,
/// and moves the name of the sorted column aside for the arrow.
final class TotalHeaderCell: NSTableHeaderCell {
    var column: ProcessColumn?
    weak var tableColumn: NSTableColumn?
    var total: String?
    /// What the column shows.
    var help: String?

    private static let totalFont = NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .medium)
    private static let nameFont = NSFont.systemFont(ofSize: 11)
    private static let sortedFont = NSFont.systemFont(ofSize: 11, weight: .semibold)

    override func draw(withFrame frame: NSRect, in view: NSView) {
        NSColor.controlBackgroundColor.setFill()
        frame.fill()
        if isHighlighted {
            NSColor.quaternaryLabelColor.setFill()
            frame.fill()
        }
        NSColor.separatorColor.setFill()
        NSRect(x: frame.minX, y: frame.maxY - 1, width: frame.width, height: 1).fill()
        drawInterior(withFrame: frame, in: view)
    }

    override func drawInterior(withFrame frame: NSRect, in view: NSView) {
        // AppKit fills the room beside the last column with a nameless copy.
        guard let column, !stringValue.isEmpty else { return }
        let sort = (view as? NSTableHeaderView)?.tableView?.sortDescriptors.first
        let ascending = sort?.key == column.rawValue ? sort?.ascending : nil
        let parts = layout(in: frame, isSorted: ascending != nil)
        if let total { draw(total, Self.totalFont, .labelColor, in: parts.total) }
        draw(
            stringValue, ascending == nil ? Self.nameFont : Self.sortedFont,
            ascending == nil ? .secondaryLabelColor : .labelColor, in: parts.name
        )
        if let ascending {
            let arrow = NSImage(systemSymbolName: ascending ? "chevron.up" : "chevron.down", accessibilityDescription: nil)?
                .withSymbolConfiguration(
                    .init(pointSize: 8, weight: .semibold).applying(.init(paletteColors: [.secondaryLabelColor]))
                )
            if let arrow {
                let size = arrow.size
                arrow.draw(in: NSRect(
                    x: parts.arrow.midX - size.width / 2, y: parts.arrow.midY - size.height / 2,
                    width: size.width, height: size.height
                ), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            }
        }
    }

    /// Where the texts go: exactly as wide as they are, unless the column is
    /// narrower. The arrow stands where it moves nothing.
    func layout(in frame: NSRect, isSorted: Bool) -> (total: NSRect, name: NSRect, arrow: NSRect) {
        let isRight = column?.isNumeric == true
        // The last header is a little wider than its column.
        let width = min(frame.width, tableColumn?.width ?? frame.width)
        let room = NSRect(
            x: frame.minX + CellMetrics.inset, y: frame.minY,
            width: max(0, width - 2 * CellMetrics.inset), height: frame.height
        )
        func place(_ text: String, _ font: NSFont, y: CGFloat, height: CGFloat, room: NSRect) -> NSRect {
            let width = min(ceil((text as NSString).size(withAttributes: [.font: font]).width), room.width)
            return NSRect(x: isRight ? room.maxX - width : room.minX, y: frame.minY + y, width: width, height: height)
        }
        let arrowRoom: CGFloat = 12
        var nameRoom = room
        if isSorted {
            nameRoom.size.width = max(0, room.width - arrowRoom)
            if isRight { nameRoom.origin.x += arrowRoom }
        }
        let total = place(total ?? "", Self.totalFont, y: 6, height: 16, room: room)
        let name = place(stringValue, isSorted ? Self.sortedFont : Self.nameFont, y: 23, height: 14, room: nameRoom)
        let arrow = NSRect(x: isRight ? name.minX - arrowRoom : name.maxX, y: name.minY, width: arrowRoom, height: name.height)
        return (total, name, arrow)
    }

    private func draw(_ text: String, _ font: NSFont, _ color: NSColor, in rect: NSRect) {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        (text as NSString).draw(in: rect, withAttributes: [.font: font, .foregroundColor: color, .paragraphStyle: style])
    }

    override func accessibilityValue() -> Any? { total }
}

/// A row with an optional tint over its usual background.
final class ProcessRowView: NSTableRowView {
    var tint: NSColor? {
        didSet { if tint != oldValue { needsDisplay = true } }
    }

    /// The selection's colour replaces the shades.
    override var isSelected: Bool {
        didSet {
            guard isSelected != oldValue else { return }
            for case let cell as ProcessCell in subviews { cell.updateShade() }
        }
    }

    override func drawBackground(in dirtyRect: NSRect) {
        super.drawBackground(in: dirtyRect)
        guard let tint else { return }
        tint.withAlphaComponent(0.22).setFill()
        dirtyRect.fill(using: .sourceOver)
    }
}

/// One process's CPU over the last 60 s as a line. The line is a shape layer
/// whose path changes once per tick: no text, no backing store to redraw.
final class SparklineCell: NSTableCellView, NSViewToolTipOwner {
    private let line = CAShapeLayer()
    private var points: [ProcessPoint] = []
    private var peak: Double?

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        wantsLayer = true
        line.fillColor = nil
        line.lineWidth = 1
        line.lineJoin = .round
        // Implicit animations would morph the path between ticks.
        line.actions = ["path": NSNull(), "strokeColor": NSNull(), "position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(line)
        updateColor()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    func show(_ points: [ProcessPoint]) {
        let newPeak = points.lazy.map(\.cpuPct).max()
        // Most processes are idle: their flat line looks the same every tick.
        let unchanged = newPeak == 0 && peak == 0 && points.count == self.points.count
        self.points = points
        peak = newPeak
        if !unchanged { redraw() }
    }

    override func layout() {
        super.layout()
        // Setting `toolTip` every tick is slow, so the text is made on hover.
        removeAllToolTips()
        addToolTip(bounds, owner: self, userData: nil)
        redraw()
    }

    private var summary: String {
        peak.map { "Peak \(ProcessFormat.percent($0))% in the last 60 s" } ?? "No CPU history"
    }

    func view(
        _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
        userData data: UnsafeMutableRawPointer?
    ) -> String {
        summary
    }

    override func accessibilityLabel() -> String? { summary }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColor()
    }

    private func updateColor() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            line.strokeColor = NSColor.controlAccentColor.cgColor
        }
    }

    private func redraw() {
        let box = bounds.insetBy(dx: CellMetrics.inset, dy: 4)
        line.frame = box
        guard let end = points.last?.time else {
            line.path = nil
            return
        }
        let path = CGMutablePath()
        path.addLines(between: SparklineShape.points(
            points.map { ($0.time, $0.cpuPct) }, end: end, window: Double(ProcessHistory.capacity),
            top: SparklineShape.cpuTop(points), size: box.size
        ))
        line.path = path
    }
}

/// One cell: a label, plus an icon and a pin in name cells, laid out by
/// frame (no Auto Layout), since a tick can bring a few dozen rows into view.
final class ProcessCell: NSTableCellView {
    private static let font = NSFont.monospacedDigitSystemFont(ofSize: CellMetrics.fontSize, weight: .regular)
    private static let nameFont = NSFont.systemFont(ofSize: CellMetrics.fontSize, weight: .medium)
    private static let lineHeight = ceil(font.ascender - font.descender + font.leading) + 1

    private let label = CellLabel(labelWithString: "")
    /// Only rows that add up several processes have one.
    private var badge: BadgeLabel?
    /// Only interpreters have one, their script, and what is paused.
    private var detail: NSTextField?
    /// Only name cells of pinned rows have one.
    private var pin: NSImageView?
    /// Only name cells have one.
    private var iconView: NSImageView?
    /// 0 to `Shade.strongest`.
    var shade = 0 {
        didSet { if shade != oldValue { updateShade() } }
    }
    /// The shade on screen.
    private var shown = 0

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        label.font = identifier.rawValue == "cell." + ProcessColumn.name.rawValue ? Self.nameFont : Self.font
        label.lineBreakMode = .byTruncatingTail
        label.cell?.truncatesLastVisibleLine = true
        addSubview(label)
        textField = label
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    /// Orange that can still be read as text on white.
    private static let pausedColor = NSColor(name: nil) {
        $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            ? .systemOrange : NSColor(srgbRed: 0.72, green: 0.35, blue: 0, alpha: 1)
    }

    /// A label a point too narrow already cuts its text off.
    private static func width(of name: String) -> CGFloat {
        ceil((name as NSString).size(withAttributes: [.font: nameFont]).width) + 2 * CellMetrics.labelPadding + 1
    }

    /// Amber: neither the selection's colour nor that of the lines. Black
    /// and white text keep a contrast of 4.9 or more on the strongest.
    private static func color(_ shade: Int, isDark: Bool) -> NSColor {
        isDark
            ? NSColor(srgbRed: 0.84, green: 0.62, blue: 0.28, alpha: [0, 0.1, 0.18, 0.27, 0.38, 0.5][shade])
            : NSColor(srgbRed: 1, green: 0.67, blue: 0.16, alpha: [0, 0.14, 0.24, 0.35, 0.47, 0.6][shade])
    }

    /// A colour of the cell's layer: nothing is drawn again for it, so a tick
    /// costs nothing for the many cells that keep their shade.
    func updateShade(force: Bool = false) {
        let wanted = (superview as? NSTableRowView)?.isSelected == true ? 0 : shade
        guard wanted != shown || force && shown != 0 else { return }
        shown = wanted
        wantsLayer = true
        let isDark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        layer?.backgroundColor = wanted == 0 ? nil : Self.color(wanted, isDark: isDark).cgColor
    }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        updateShade()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateShade(force: true)
    }

    override func layout() {
        super.layout()
        let h = Self.lineHeight
        let isName = iconView != nil
        var x = isName ? 2 : CellMetrics.inset - CellMetrics.labelPadding
        if let iconView {
            iconView.frame = NSRect(x: x, y: ((bounds.height - 16) / 2).rounded(), width: 16, height: 16)
            x += 20
        }
        if let pin, !pin.isHidden {
            pin.frame = NSRect(x: x - 1, y: ((bounds.height - 12) / 2).rounded(), width: 12, height: 12)
            x += 13
        }
        let y = ((bounds.height - h) / 2).rounded()
        let end = bounds.width - CellMetrics.inset + CellMetrics.labelPadding
        var room = max(0, end - x)
        let badge = badge.flatMap { $0.isHidden ? nil : $0 }
        let detail = detail.flatMap { $0.isHidden ? nil : $0 }
        if badge != nil || detail != nil {
            // The badge always shows, then as much of the name as there is
            // room for, then the rest.
            let badgeWidth = badge.map { $0.wantedWidth + 4 } ?? 0
            room = min(room, max(0, end - x - badgeWidth), Self.width(of: label.stringValue))
            var next = x + room + 4
            if let badge {
                badge.frame = NSRect(
                    x: next, y: ((bounds.height - BadgeLabel.height) / 2).rounded(), width: badge.wantedWidth,
                    height: BadgeLabel.height
                )
                next += badgeWidth
            }
            detail?.frame = NSRect(x: next, y: y, width: end - next < 20 ? 0 : end - next, height: h)
        }
        label.frame = NSRect(x: x, y: y, width: room, height: h)
    }

    func show(
        _ text: String, title: RowTitle?, alignment: NSTextAlignment, dimmed: Bool, tooltip: String?, pinned: Bool,
        icon: NSImage?
    ) {
        if let title { show(title) }
        if let icon {
            if iconView == nil {
                let view = NSImageView()
                view.imageScaling = .scaleProportionallyUpOrDown
                addSubview(view)
                iconView = view
                needsLayout = true
            }
            if iconView?.image !== icon { iconView?.image = icon }
        }
        if pinned, pin == nil {
            let image = NSImageView(image: NSImage(systemSymbolName: "pin.fill", accessibilityDescription: "Pinned") ?? NSImage())
            image.symbolConfiguration = .init(pointSize: 9, weight: .regular)
            image.contentTintColor = .systemOrange
            addSubview(image)
            pin = image
            needsLayout = true
        }
        if let pin, pin.isHidden == pinned {
            pin.isHidden = !pinned
            needsLayout = true
        }
        if label.stringValue != text {
            label.stringValue = text
            if badge != nil || detail != nil { needsLayout = true }
        }
        if label.alignment != alignment { label.alignment = alignment }
        let color: NSColor = dimmed ? .secondaryLabelColor : .labelColor
        if label.textColor != color { label.textColor = color }
        if toolTip != tooltip { toolTip = tooltip }
    }

    /// The badge and the grey text beside the name.
    private func show(_ title: RowTitle) {
        label.spoken = title.spoken
        if title.badge != nil, badge == nil {
            let new = BadgeLabel(labelWithString: "")
            new.setAccessibilityElement(false) // the name says it
            addSubview(new)
            badge = new
        }
        if let badge, badge.isHidden != (title.badge == nil) || badge.stringValue != title.badge ?? "" {
            badge.stringValue = title.badge ?? ""
            badge.isHidden = title.badge == nil
            needsLayout = true
        }
        if title.detail != nil, detail == nil {
            let new = NSTextField(labelWithString: "")
            new.font = .systemFont(ofSize: CellMetrics.fontSize)
            new.textColor = .secondaryLabelColor
            new.lineBreakMode = .byTruncatingTail
            new.setAccessibilityElement(false)
            addSubview(new)
            detail = new
        }
        if let detail {
            let color: NSColor = title.isPaused ? Self.pausedColor : .secondaryLabelColor
            if detail.textColor != color { detail.textColor = color }
        }
        if let detail, detail.isHidden != (title.detail == nil) || detail.stringValue != title.detail ?? "" {
            detail.stringValue = title.detail ?? ""
            detail.isHidden = title.detail == nil
            needsLayout = true
        }
    }
}

/// A name whose badge and grey text are read out with it.
private final class CellLabel: NSTextField {
    var spoken: String?
    override func accessibilityValue() -> String? { spoken ?? stringValue }
}

/// A count in a small grey capsule.
private final class BadgeLabel: NSTextField {
    static let height: CGFloat = 14
    /// With room at both ends.
    var wantedWidth: CGFloat { max(ceil(intrinsicContentSize.width) + 6, Self.height + 3) }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        font = .monospacedDigitSystemFont(ofSize: 10, weight: .medium)
        textColor = .secondaryLabelColor
        alignment = .center
        wantsLayer = true
        layer?.cornerRadius = Self.height / 2
        updateColor()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColor()
    }

    private func updateColor() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = NSColor.quaternaryLabelColor.cgColor
        }
    }
}

/// Icons for executable paths. A path inside an `.app` bundle gets the
/// outermost bundle's icon (so an app's helpers look like the app); any
/// other path gets the generic executable icon. Cached per bundle, so each
/// app's icon is loaded once.
@MainActor
enum ProcessIcons {
    private static var bundles: [String: NSImage] = [:]
    private static let generic: NSImage = {
        let image = NSWorkspace.shared.icon(for: .unixExecutable)
        image.size = NSSize(width: 16, height: 16)
        return image
    }()

    static func icon(forPath path: String?) -> NSImage {
        guard let path else { return generic }
        let bundle: String
        if let range = path.range(of: ".app/") {
            bundle = String(path[..<range.lowerBound]) + ".app"
        } else if path.hasSuffix(".app") {
            bundle = path
        } else {
            return generic
        }
        if let image = bundles[bundle] { return image }
        let image = NSWorkspace.shared.icon(forFile: bundle)
        image.size = NSSize(width: 16, height: 16)
        bundles[bundle] = image
        return image
    }
}
