import Testing
@testable import MetronKit

@Suite struct ColumnWidthsTests {
    private let columns: [ProcessColumn] = [.name, .pid, .cpu]
    private let widths = ColumnWidths(defaults: [.name: 240, .pid: 60, .cpu: 60])

    private func shown(_ w: ColumnWidths, in available: Double) -> [Double] {
        let stretch = w.stretch(columns, spacing: 5, available: available)
        return columns.map { w.width($0, stretch: stretch) }
    }

    @Test func aWiderWindowStretchesEveryColumnAlike() {
        #expect(shown(widths, in: 375) == [240, 60, 60])
        #expect(shown(widths, in: 555) == [360, 90, 90])
        #expect(shown(widths, in: 5000) == [384, 96, 96]) // the rest stays empty
    }

    /// Name shrank for good each time the window did.
    @Test func aNarrowWindowTakesNothingFromTheColumns() {
        #expect(shown(widths, in: 100) == [240, 60, 60]) // scrolls sideways
        #expect(shown(widths, in: 0) == [240, 60, 60])
    }

    /// It is saved without the stretch, so it doesn't grow at every launch.
    @Test func aChosenWidthKeepsItsShareAtAnyWindowSize() {
        var w = widths
        let stretch = w.stretch(columns, spacing: 5, available: 555)
        w.choose(300, for: .name, stretch: stretch)
        #expect(abs(w.chosen[.name]! - 200) < 0.001 && w.chosen.count == 1)
        #expect(shown(w, in: 375)[0] == 225) // 360 / 320
    }

    @Test func savedNonsenseDoesntHideAColumn() {
        let w = ColumnWidths(defaults: [.name: 240, .pid: 60, .cpu: 60], chosen: [.name: 2, .cpu: .nan])
        #expect(w.width(.name, stretch: 1) == 120 && w.width(.cpu, stretch: 1) == 36)
    }
}
