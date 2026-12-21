import AppKit
import MetronKit
import SwiftUI
import Testing

/// What the process list does, in the real window's content, off screen.
/// Keys, menu items and clicks on triangles go straight to the list.
@Suite(.serialized) @MainActor struct GridTests {
    /// The window's content and its list. Settings are forgotten around it.
    @MainActor private final class Screen {
        let model: MetronModel
        let window: NSWindow
        let outline: NSOutlineView

        init(_ model: MetronModel, keepsSettings: Bool = false) throws {
            if !keepsSettings { forgetSavedState() }
            self.model = model
            let host = NSHostingView(rootView: ContentView(model: model))
            window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 1500, height: 900),
                styleMask: .borderless, backing: .buffered, defer: false
            )
            window.isReleasedWhenClosed = false
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            func find(in view: NSView) -> NSOutlineView? {
                if let outline = view as? NSOutlineView, outline.tableColumns.count > 5 { return outline }
                return view.subviews.lazy.compactMap(find).first
            }
            outline = try #require(find(in: host))
        }

        /// Lets the list tell the model, and the model the list.
        func settle() async {
            for _ in 0..<3 {
                turn()
                await Task.yield()
            }
        }

        private func turn() {
            window.contentView?.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
        }

        func close() {
            window.contentView = nil
            window.close()
            forgetSavedState()
        }

        var columns: Set<String> {
            Set(outline.tableColumns.filter { !$0.isHidden }.map { $0.identifier.rawValue })
        }

        func row(_ pid: Int32) -> Int? {
            (0..<outline.numberOfRows).first { (outline.item(atRow: $0) as? ProcessGridView.PidItem)?.pid == pid }
        }

        func text(_ pid: Int32, _ column: ProcessColumn) -> String? {
            guard let row = row(pid) else { return nil }
            let index = outline.column(withIdentifier: .init(column.rawValue))
            let cell = outline.view(atColumn: index, row: row, makeIfNecessary: true) as? NSTableCellView
            return cell?.textField?.stringValue
        }

        func isOpen(_ pid: Int32) -> Bool {
            row(pid).map { outline.isItemExpanded(outline.item(atRow: $0)) } ?? false
        }

        func choose(_ title: String) async throws {
            let header = outline.headerView?.menu
            let menu = try #require(header)
            menu.delegate?.menuNeedsUpdate?(menu)
            menu.performActionForItem(at: try #require(menu.items.firstIndex { $0.title == title }))
            await settle()
        }

        func press(_ key: String, code: UInt16) async throws {
            let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: code
            )
            outline.keyDown(with: try #require(event))
            await settle()
        }
    }

    // MARK: Columns

    @Test func aNewUserSeesTheEssentialColumns() async throws {
        let screen = try Screen(Fixture.model())
        defer { screen.close() }
        #expect(screen.columns == Set(ColumnPreset.essential.columns.map(\.rawValue)))
        await screen.settle()
        #expect(screen.model.shownColumns == ColumnPreset.essential.columns)
        try await screen.choose("Everything")
        #expect(screen.columns.count == ProcessColumn.allCases.count)
        try await screen.choose("CPU")
        #expect(screen.model.shownColumns == ColumnPreset.cpu.columns)
    }

    @Test func aSavedLayoutIsKept() async throws {
        // As a version without the new columns left it.
        let first = try Screen(Fixture.model())
        try await first.choose("Everything")
        for name in ["gpu", "neural", "network", "user"] {
            first.outline.tableColumn(withIdentifier: .init(name))?.isHidden = true
        }
        first.window.contentView = nil
        UserDefaults.standard.removeObject(forKey: "ProcessGrid.knownColumns")

        let old = try Screen(Fixture.model(), keepsSettings: true)
        let everything = Set(ProcessColumn.allCases.map(\.rawValue))
        #expect(old.columns == everything.subtracting(["gpu", "neural", "network", "user"]))
        // Once the user shows one of them, it stays.
        try await old.choose("GPU %")
        old.window.contentView = nil
        let next = try Screen(Fixture.model(), keepsSettings: true)
        defer { next.close() }
        #expect(next.columns.contains("gpu") && !next.columns.contains("network"))
    }

    // MARK: Apps

    @Test func appsStartClosedAndOpenOnDemand() async throws {
        let screen = try Screen(Fixture.model(pinned: [], layout: .apps))
        defer { screen.close() }
        #expect(screen.text(Fixture.orbit, .name) == "Orbit (4)")
        #expect(!screen.isOpen(Fixture.orbit) && screen.row(Fixture.renderer) == nil)

        // The inspector's list of processes selects one.
        screen.model.selectedPid = Fixture.renderer
        await screen.settle()
        #expect(screen.isOpen(Fixture.orbit))
        #expect(screen.outline.selectedRow == screen.row(Fixture.renderer))
        #expect(!screen.isOpen(Fixture.quill))
    }

    @Test func searchingOpensAppsForAMomentOnly() async throws {
        let screen = try Screen(Fixture.model(pinned: [], layout: .apps))
        defer { screen.close() }
        screen.model.query.filter = "renderer"
        await screen.settle()
        #expect(screen.isOpen(Fixture.orbit) && screen.row(Fixture.renderer) != nil)
        screen.model.query.filter = "orbit"
        await screen.settle()
        #expect(!screen.isOpen(Fixture.orbit)) // the app itself was meant
        screen.model.query.filter = ""
        await screen.settle()
        #expect(!screen.isOpen(Fixture.orbit) && !screen.isOpen(Fixture.quill))
    }

    // MARK: Closed rows

    @Test func closingARowAddsItsProcessesUp() async throws {
        let screen = try Screen(Fixture.model(pinned: []))
        defer { screen.close() }
        let build: Int32 = 3305
        #expect(screen.text(build, .name) == "build · build.py")
        screen.outline.collapseItem(screen.outline.item(atRow: try #require(screen.row(build))))
        await screen.settle()
        #expect(screen.text(build, .name) == "build · build.py (Σ 3)")
        let sum = try #require(screen.model.arrangement.shown(build)?.cpuPct)
        #expect(sum > 300 && screen.text(build, .cpu) == ProcessFormat.percent(sum))

        // A search opens it, and afterwards it is closed again.
        screen.model.query.filter = "compiler"
        await screen.settle()
        #expect(screen.isOpen(build) && screen.text(build, .name) == "build · build.py")
        screen.model.query.filter = ""
        await screen.settle()
        #expect(!screen.isOpen(build) && screen.text(build, .name) == "build · build.py (Σ 3)")

        // Another window starts where this one was.
        let again = try Screen(screen.model)
        #expect(!again.isOpen(build) && again.text(build, .name) == "build · build.py (Σ 3)")
        again.window.contentView = nil

        screen.outline.expandItem(screen.outline.item(atRow: try #require(screen.row(build))))
        await screen.settle()
        #expect(screen.text(build, .name) == "build · build.py" && screen.model.collapsed.isEmpty)
    }

    // MARK: Order

    @Test func spaceHoldsTheOrder() async throws {
        let screen = try Screen(Fixture.model(pinned: [], layout: .flat))
        defer { screen.close() }
        let model = screen.model
        let before = model.arrangement.roots
        try await screen.press(" ", code: 49)
        #expect(model.holdsOrder)

        // The quiet one is now the busiest, and somebody new appears.
        var next = Fixture.snapshot()
        next.takenAtMs += 2000
        let quiet = try #require(next.processes.firstIndex { $0.pid == 3490 })
        next.processes[quiet].cpuAvgPct = 900
        next.processes[quiet].cpuPct = 900
        var new = next.processes[quiet]
        (new.pid, new.name) = (5000, "newcomer")
        next.processes.append(new)
        model.apply(
            SamplerActor.Tick(snapshot: next, duration: .zero, recording: nil, qosTimes: []),
            inspecting: nil, thermal: .nominal
        )
        await screen.settle()
        #expect(model.arrangement.roots.filter(before.contains) == before.filter(model.arrangement.roots.contains))
        #expect(model.arrangement.roots.last == 5000)
        #expect(screen.text(3490, .cpu) == "900.0")

        try await screen.press(" ", code: 49)
        #expect(!model.holdsOrder && model.arrangement.roots.first == 3490)
        // Another sort is a new order, held or not.
        model.holdsOrder = true
        model.query.sort = .name
        model.query.ascending = true
        #expect(model.arrangement.rows[model.arrangement.roots[0]]?.name == "build")
    }

    // MARK: What is read

    /// Figures that cost extra are read only while something shows them.
    @Test func onlyWhatIsShownIsRead() async throws {
        let screen = try Screen(Fixture.model(pinned: []))
        defer { screen.close() }
        let model = screen.model
        await screen.settle()
        #expect(model.extras == Extras(processGpu: true, processNetwork: true)) // the first columns
        try await screen.choose("CPU")
        #expect(model.extras == .none)
        model.openTile = .gpu
        #expect(model.extras == Extras(processGpu: true, processNetwork: false))
        model.openTile = .disk
        #expect(model.extras == .none)
        model.query.filter = "net:>1"
        #expect(model.extras == Extras(processGpu: false, processNetwork: true))
        model.query.filter = ""
        model.selectedPid = Fixture.renderer // the inspector shows both
        #expect(model.extras == Extras(processGpu: true, processNetwork: true))
    }

    // MARK: Tiles and apps

    @Test func hiddenTilesAreRemembered() {
        forgetSavedState()
        defer { forgetSavedState() }
        let snapshot = Fixture.snapshot(battery: Fixture.battery)
        MetronModel(thermal: .nominal).hiddenTiles = [.battery, .power]
        let hidden = MetronModel(thermal: .nominal).hiddenTiles
        #expect(hidden == [.battery, .power])
        #expect(TilesRow.width(for: snapshot, hidden: hidden) < TilesRow.width(for: snapshot))
        // Network and disk share a place.
        #expect(TilesRow.width(for: snapshot, hidden: [.disk]) == TilesRow.width(for: snapshot))
        #expect(TilesRow.width(for: snapshot, hidden: Set(TileKind.allCases)) == 0)
    }

    @Test func anAppOfTheMenuBarPanelIsSelected() throws {
        let app = try #require(busiestApps(Fixture.snapshot(), limit: 1).first)
        #expect(app.name == "Quill" && app.count > 1)
        let tree = Fixture.model(pinned: [])
        tree.select(app)
        #expect(tree.selectedPid == Fixture.compiler) // its busiest process
        let apps = Fixture.model(pinned: [], layout: .apps)
        apps.select(app)
        #expect(apps.selectedPid == Fixture.quill && apps.inspected?.name == "Quill")
    }
}
