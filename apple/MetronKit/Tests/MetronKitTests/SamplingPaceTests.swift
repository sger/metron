import Foundation
import MetronKit
import Testing

@Suite struct SamplingPaceTests {
    private func pace(
        visible: Bool = false, hidden: Bool = false, panel: Bool = false, menuBar: Bool = false, recording: Bool = false
    ) -> SamplingPace? {
        SamplingPace(visible: visible, hidden: hidden, panel: panel, menuBar: menuBar, recording: recording)
    }

    @Test func paceFollowsWhoIsLooking() {
        #expect(pace(visible: true) == .live)
        #expect(pace(visible: true, hidden: true, menuBar: true, recording: true) == .live)
        #expect(pace(hidden: true) == .background(seconds: 3))
        #expect(pace(menuBar: true) == .background(seconds: 3))
        #expect(pace(panel: true, menuBar: true) == .background(seconds: 1))
        #expect(pace(hidden: true, recording: true) == .background(seconds: 1))
        #expect(pace(menuBar: true, recording: true) == .background(seconds: 1))
        #expect(pace(recording: true) == .background(seconds: 1))
        #expect(pace() == nil)
    }

    private let start = ContinuousClock.now
    private func at(_ seconds: Double) -> ContinuousClock.Instant { start + .seconds(seconds) }

    @Test func samplesStayOnTheGrid() {
        var schedule = TickSchedule(start: start)
        #expect(schedule.due(every: 1) == at(1))
        schedule.ticked(at: at(1.2), every: 1) // a little late
        #expect(schedule.due(every: 1) == at(2))
        // The window was covered: counted from the last sample.
        #expect(schedule.due(every: 3) == at(4))
    }

    @Test func aNewViewerDoesNotWait() {
        var schedule = TickSchedule(start: start)
        schedule.hurry()
        #expect(schedule.due(every: 1) == at(0.5)) // just sampled
        schedule.ticked(at: at(2.4), every: 1) // shown 2.4 s after the last sample
        #expect(schedule.due(every: 1) == at(3.4))
    }

    /// The clock goes on while the Mac sleeps.
    @Test func aNightAsleepIsNotMadeUpFor() {
        var schedule = TickSchedule(start: start)
        schedule.ticked(at: at(8 * 3600), every: 1)
        #expect(schedule.due(every: 1) == at(8 * 3600 + 1))
    }
}
