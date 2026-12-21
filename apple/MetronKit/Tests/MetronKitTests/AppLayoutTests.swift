import Foundation
import Testing
@testable import MetronKit

/// The Apps layout, totals of closed rows and the held order.
@Suite struct AppLayoutTests {
    private let apps = [
        AppInfo(id: 50, name: "Orbit", path: "/Applications/Orbit.app"),
        AppInfo(id: 60, name: "Quill", path: "/Applications/Quill.app"),
    ]
    private let orbit = AppInfo.rowId(50), quill = AppInfo.rowId(60)

    /// Orbit has three processes, Quill one, launchd belongs to no app.
    private let rows = [
        row(1, "launchd", user: "root", cpu: nil),
        row(10, parent: 1, "Orbit", cpu: 5, app: 50, memory: 100, gpu: 1),
        row(11, parent: 10, "Orbit Helper", cpu: 40, app: 50, memory: 200, gpu: 2),
        row(12, parent: 10, "crashpad", cpu: 0, app: 50, memory: 7),
        row(20, parent: 1, "Quill", cpu: 20, app: 60, memory: 50),
    ]

    private func byApp(
        _ rows: [ProcessRow]? = nil, exited: [ProcessRow] = [], scope: ProcessScope = .all, filter: String = "",
        pinned: Set<String> = []
    ) -> ProcessArrangement {
        arrange(
            rows ?? self.rows, exited: exited, apps: apps,
            query: ProcessQuery(scope: scope, layout: .apps, filter: filter, pinned: pinned)
        )
    }

    @Test func oneRowPerApp() {
        let a = byApp()
        // By the app's total; Quill's only process stands for itself.
        #expect(a.roots == [orbit, 20, 1])
        #expect(a.children(of: orbit) == [11, 10, 12])
        let total = a.shown(orbit)!
        #expect(total.cpuPct == 45 && total.footprintBytes == 307 && total.gpuPct == 3)
        #expect(total.user == "dev" && total.path == "/Applications/Orbit.app" && !total.restricted)
        #expect(total.netInPerS == nil)
        #expect(a.title(of: orbit) == RowTitle(name: "Orbit", badge: "3", spoken: "Orbit, 3 processes"))
        #expect(a.title(of: 11) == RowTitle(name: "Orbit Helper", spoken: "Orbit Helper"))
        #expect(a.totalsNote(for: orbit)?.contains("3 processes") == true)
        #expect(a.matchedCount == 5) // processes, not rows
    }

    @Test func hiddenProcessesStillCount() {
        let active = byApp(scope: .active)
        #expect(active.roots == [orbit, 20])
        #expect(active.children(of: orbit) == [11, 10])
        #expect(active.title(of: orbit).badge == "3")
        #expect(active.shown(orbit)?.footprintBytes == 307)
        #expect(active.groups[orbit]?.isWhole == false)
    }

    @Test func searchingForAnAppListsItWhole() {
        let app = byApp(filter: "orbit")
        #expect(app.roots == [orbit] && app.children(of: orbit).count == 3)
        #expect(app.groups[orbit]?.isWhole == true && app.isFiltered)
        let helper = byApp(filter: "helper")
        #expect(helper.children(of: orbit) == [11])
        #expect(helper.groups[orbit]?.isWhole == false)
        #expect(helper.matched?.count == 1 && helper.matched?.cpuPct == 40)
        #expect(byApp().matched == nil)
    }

    @Test func pinning() {
        // The app by its name, though a process has that name too.
        let app = byApp(filter: "quill", pinned: ["Orbit"])
        #expect(app.roots == [orbit, 20])
        // One of its processes moves out, and still counts for the app.
        let one = byApp(pinned: ["crashpad"])
        #expect(one.roots == [12, orbit, 20, 1])
        #expect(one.children(of: orbit) == [11, 10] && one.title(of: orbit).badge == "3")
    }

    @Test func anAppThatQuits() {
        let gone = Array(rows[1...3])
        let a = byApp([rows[0], rows[4]], exited: gone)
        #expect(a.groups[orbit] == nil)
        #expect(Set(a.roots) == [1, 10, 11, 12, 20])
        // Only one left: no group, but its row is there for the tick that
        // still shows the old order.
        let one = byApp([rows[0], rows[1], rows[4]], exited: [rows[2]])
        #expect(!one.roots.contains(orbit) && one.rows[orbit] != nil)
        #expect(!one.keepingOrder(of: byApp()).exited.contains(orbit))
    }

    @Test func rowIdsAreNeverRealPids() {
        for id: UInt64 in [0, 1, 50, UInt64(Int32.max) - 1, UInt64(Int32.max), .max] {
            #expect(AppInfo.rowId(id) < 0)
        }
        #expect(AppInfo.rowId(1) != AppInfo.rowId(2))
    }

    @Test func appsHaveACpuHistory() {
        var history = ProcessHistory()
        history.append(snapshot(second: 1, rows))
        history.append(snapshot(second: 2, Array(rows[0...1])))
        let points = history.points(for: ProcessKey(pid: orbit, startTimeMs: nil))
        #expect(points.map(\.cpuPct) == [45, 5])
    }

    // MARK: Closed rows of the tree

    @Test func closedRowsAddUp() {
        let query = ProcessQuery(layout: .tree)
        let open = arrange(rows, query: query)
        #expect(open.children(of: 1) == [20, 10])
        let closed = arrange(rows, query: query, collapsed: [10, 20, 999])
        // 45 % with its helpers, so it now comes before Quill.
        #expect(closed.children(of: 1) == [10, 20])
        #expect(closed.shown(10)?.cpuPct == 45 && closed.rows[10]?.cpuPct == 5)
        #expect(closed.shown(10)?.name == "Orbit")
        #expect(closed.title(of: 10) == RowTitle(name: "Orbit", badge: "Σ 2", spoken: "Orbit, and 2 processes below it"))
        #expect(closed.totals.keys.sorted() == [10]) // 20 has nothing below it
        #expect(closed.processes(in: 10).count == 3 && closed.processes(in: 10).first?.pid == 10)
        #expect(closed.processes(in: 20).map(\.pid) == [20])
        // The whole subtree, and what the scope hides.
        let root = arrange(rows, query: ProcessQuery(scope: .active), collapsed: [1])
        #expect(root.shown(1)?.cpuPct == 65 && root.title(of: 1).badge == "Σ 4")
    }

    @Test func searchingOpensEverything() {
        let a = arrange(rows, query: ProcessQuery(filter: "helper"), collapsed: [10])
        #expect(a.totals.isEmpty)
    }

    // MARK: Held order

    @Test func heldRowsKeepTheirPlace() {
        let query = ProcessQuery(layout: .flat)
        let old = arrange([row(1, cpu: 9), row(2, cpu: 5), row(3, cpu: 1)], query: query)
        #expect(old.roots == [1, 2, 3])
        // 3 is now busiest, 2 ended, and 4 and 5 started.
        let now = arrange([row(1, cpu: 0), row(3, cpu: 99), row(4, cpu: 50), row(5, cpu: 60)], query: query)
        let held = now.holdingOrder(of: old)
        #expect(held.roots == [1, 3, 5, 4])
        #expect(held.rows[3]?.cpuPct == 99)
        let later = arrange([row(1), row(3), row(4, cpu: 7), row(5)], query: query)
        #expect(later.holdingOrder(of: held).roots == [1, 3, 5, 4])
    }

    @Test func heldTreeKeepsEachLevel() {
        let old = arrange(rows, query: ProcessQuery(layout: .tree))
        var changed = rows
        changed[3].cpuPct = 90
        changed.append(row(13, parent: 10, "new", cpu: 95))
        let held = arrange(changed, query: ProcessQuery(layout: .tree)).holdingOrder(of: old)
        #expect(held.children(of: 1) == [20, 10])
        #expect(held.children(of: 10) == [11, 12, 13])
    }

    // MARK: Columns

    @Test func presets() {
        for preset in ColumnPreset.allCases {
            #expect(preset.columns.contains(.name) && preset.columns.contains(.cpu), "\(preset)")
        }
        #expect(ColumnPreset.everything.columns.count == ProcessColumn.allCases.count)
        #expect(ColumnPreset.essential.columns.count == 8)
    }

    @Test func names() {
        let a = arrange([row(7, "python3", script: "train.py")], query: ProcessQuery())
        #expect(a.title(of: 7) == RowTitle(name: "python3", detail: "train.py", spoken: "python3, train.py"))
        #expect(a.totalsNote(for: 7) == nil && a.title(of: 8).name == "")
    }

    @Test func pausedRowsSaySo() {
        var script = row(7, "python3", script: "train.py")
        script.status = .stopped
        let title = arrange([script], query: ProcessQuery()).title(of: 7)
        #expect(title == RowTitle(
            name: "python3", detail: "Paused · train.py", isPaused: true, spoken: "python3, train.py, paused"
        ))
        #expect(!arrange([], exited: [script], query: ProcessQuery()).title(of: 7).isPaused)

        // An app is paused when everything of its bundle is; what was only
        // started from it doesn't count.
        var rows = rows
        for (i, name) in [(1, "MacOS/Orbit"), (2, "Helpers/Orbit Helper")] {
            rows[i].path = "/Applications/Orbit.app/Contents/" + name
        }
        rows[3].path = "/usr/local/bin/build"
        #expect(!byApp(rows).title(of: orbit).isPaused)
        rows[1].status = .stopped
        #expect(!byApp(rows).title(of: orbit).isPaused)
        rows[2].status = .stopped
        let paused = byApp(rows).title(of: orbit)
        #expect(paused.isPaused && paused.detail == "Paused" && paused.spoken == "Orbit, 3 processes, paused")
        // Only the other program stands still.
        (rows[1].status, rows[2].status, rows[3].status) = (.running, .running, .stopped)
        #expect(!byApp(rows).title(of: orbit).isPaused)
    }
}
