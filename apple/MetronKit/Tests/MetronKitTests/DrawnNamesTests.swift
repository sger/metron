import Testing
@testable import MetronKit

@Suite struct DrawnNamesTests {
    @Test func aNameKeepsItsColour() {
        var drawn = DrawnNames()
        drawn.draw(["a", "b", "c"])
        #expect(drawn.entries.map(\.slot) == [0, 1, 2])
        drawn.toggle("a")
        #expect(drawn.names == ["b", "c"] && drawn.slot("b") == 1 && drawn.slot("a") == nil)
        drawn.toggle("d") // takes the free colour
        #expect(drawn.slot("d") == 0 && drawn.slot("c") == 2)
        drawn.draw(["c"])
        #expect(drawn.names == ["b", "c", "d"])
    }

    @Test func theOldestMakesRoom() {
        var drawn = DrawnNames()
        drawn.draw(["a", "b", "c", "d", "e"])
        drawn.draw(["a", "f"])
        #expect(drawn.names == ["a", "c", "d", "e", "f"])
        #expect(Set(drawn.entries.map(\.slot)).count == 5)
        drawn.draw(["1", "2", "3", "4", "5", "6"])
        #expect(drawn.names == ["1", "2", "3", "4", "5"])
    }

    /// One spike after the other is looked at; the chosen name stays.
    @Test func namesOfAMarkGiveWayToTheNext() {
        var drawn = DrawnNames()
        drawn.draw(["mine"])
        drawn.pass(["cargo", "rustc"])
        #expect(drawn.names == ["mine", "cargo", "rustc"])
        drawn.pass(["rustc", "mine"])
        #expect(drawn.names == ["mine", "rustc"])
        drawn.draw(["rustc"]) // chosen now, so it stays too
        drawn.pass(["syncd"])
        #expect(drawn.names == ["mine", "rustc", "syncd"])
    }

    @Test func graphsEndAtRoundFigures() {
        #expect([0, 10, 11, 47, 164, 579, 1500].map(Figure.cpu.top) == [10, 10, 20, 50, 200, 1000, 2000])
        #expect(Figure.gpu.top(peak: 3) == 100)
        let kb = 1024.0, mb = 1_048_576.0
        #expect([0, 101 * kb, 500 * kb, 501 * kb, 1.4 * mb, 90 * mb].map(Figure.network.top)
            == [100 * kb, 200 * kb, 500 * kb, 1 * mb, 2 * mb, 100 * mb])
        #expect(Figure.cpu.text(3.21) == "3.2%" && Figure.cpu.text(163.8) == "164%")
    }

    @Test func anAppsRowMeansItsBusiestNames() {
        let rows = [
            row(10, "Safari", cpu: 5, app: 1), row(11, "WebContent", cpu: 40, app: 1),
            row(12, "WebContent", cpu: 1, app: 1), row(20, "zsh", cpu: 90),
        ]
        let app = AppInfo(id: 1, name: "Safari", path: nil)
        let all = arrange(rows, apps: [app], query: ProcessQuery(scope: .all, layout: .apps))
        #expect(all.historyNames(app.rowId) == ["WebContent", "Safari"], "\(all.historyNames(app.rowId))")
        #expect(all.historyNames(20) == ["zsh"])
        #expect(all.historyNames(999).isEmpty)
    }
}
