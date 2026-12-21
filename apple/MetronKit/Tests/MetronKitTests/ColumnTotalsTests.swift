import Foundation
import Testing
@testable import MetronKit

@Suite struct ColumnTotalsTests {
    private func mac() -> Snapshot {
        var s = snapshot(second: 1, [row(1, cpu: 50), row(2)], cpu: 40, tierLoad: [50, 30], chipW: 0.4)
        s.gpu = GpuInfo(freqMhz: nil, activePct: 12.4)
        s.memory = MemoryInfo(ramTotal: 48 << 30, ramUsed: 24 << 30, swapTotal: 0, swapUsed: 0, pressurePct: nil)
        s.network = NetworkInfo(inPerS: 2048, outPerS: 1024, vpnInPerS: 1024, vpnOutPerS: 0)
        s.disk = DiskInfo(readPerS: 0, writtenPerS: 1_048_576, drives: [])
        return s
    }

    @Test func theWholeMacInTheColumnsUnits() {
        let totals = columnTotals(mac(), listed: 2, matched: nil)
        #expect(totals.mapValues(\.text) == [
            .name: "2 processes", .cpu: "400%", // of one core, like the rows: 40 % of ten cores
            .topTier: "250%", .gpu: "12%", .footprint: "24.0 GB", .network: "3.0 KB/s", .diskIO: "1.0 MB/s",
            .energy: "400 mW",
        ])
        #expect(totals[.cpu]?.note.hasPrefix("This Mac: 4.0 of 10 cores busy.") == true)
        #expect(totals[.topTier]?.note.hasPrefix("This Mac: 2.5 of 5 Super cores busy.") == true)
        #expect(totals[.footprint]?.note.contains("of 48.0 GB") == true)
    }

    @Test func theCountSaysWhatIsListed() {
        let s = snapshot(second: 1, (1...30).map { row($0) })
        #expect(columnTotals(s, listed: 30, matched: nil)[.name]?.text == "30 processes")
        #expect(columnTotals(s, listed: 4, matched: nil)[.name]?.text == "4 of 30 processes")
    }

    @Test func whatIsMissingIsLeftOut() {
        let bare = snapshot(second: 1, [], tierLoad: [30], chipW: nil, pressure: nil)
        #expect(Set(columnTotals(bare, listed: 0, matched: nil).keys) == [.name, .cpu]) // and one tier alone says nothing new
    }

    @Test func aSearchShowsWhatWasFound() {
        var found = ProcessTotals()
        found.add(row(1, cpu: 120, memory: 1 << 30, gpu: 3))
        found.add(row(2, cpu: 30.4, memory: 1 << 30))
        let totals = columnTotals(mac(), listed: 2, matched: found)
        // Not the Mac's figure where the processes have none.
        #expect(totals.mapValues(\.text) == [.name: "2 found", .cpu: "150%", .footprint: "2.0 GB", .gpu: "3%"])
        #expect(totals[.cpu]?.note == "The 2 processes found, added up.")
        #expect(totals[.footprint]?.note.contains("more than once") == true)
        let none = columnTotals(mac(), listed: 0, matched: ProcessTotals())
        #expect(none.mapValues(\.text) == [.name: "0 found"])
    }

    @Test func shadesHaveAFixedScale() {
        func cpu(_ v: Double?) -> Int { Shade.of(.cpu, row(1, cpu: v)) }
        #expect([0, 4.9, 5, 25, 50, 99.9, 100, 400, 1500].map(cpu) == [0, 0, 1, 2, 3, 3, 4, 5, 5])
        #expect(cpu(nil) == 0 && cpu(.nan) == 0)
        #expect(Shade.of(.footprint, row(1, memory: 512 << 20)) == 1)
        #expect(Shade.of(.footprint, row(1, memory: 64 << 30)) == Shade.strongest)
        var busy = row(1, gpu: 60)
        (busy.netInPerS, busy.diskWrittenPerS, busy.powerW) = (900_000, 20e6, 0.04)
        #expect(Shade.of(.gpu, busy) == 4 && Shade.of(.network, busy) == 1 && Shade.of(.diskIO, busy) == 3)
        #expect(Shade.of(.energy, busy) == 0)
        // Text and counts have no scale.
        #expect(ProcessColumn.allCases.filter { Shade.of($0, row(500, threads: 900)) > 0 }.isEmpty)
    }
}
