import Foundation
import Testing
@testable import MetronKit

@Suite struct GraphMarkerTests {
    let t0 = Date(timeIntervalSince1970: 1_000_000)
    func at(_ s: Double) -> Date { t0.addingTimeInterval(s) }
    var window: ClosedRange<Date> { at(0)...at(300) }

    func event(_ s: Double, _ kind: MetronEvent.Kind, _ name: String) -> MetronEvent {
        MetronEvent(time: at(s), kind: kind, pid: 1, name: name, detail: "90% CPU")
    }

    @Test func onlySpikesAndAlertsInsideTheWindow() {
        let events = [
            event(-5, .spike, "old"), event(10, .started, "x"), event(20, .spike, "cargo"),
            event(30, .alert, "rustc"), event(40, .thermal, "t"), event(301, .spike, "future"),
        ]
        let m = GraphMarkers(window: window, events: events, recordings: [])
        #expect(m.markers.map(\.label) == ["cargo", "rustc"])
        #expect(m.markers.map(\.kind) == [.spike, .alert])
        #expect(m.markers.map(\.time) == [at(20), at(30)])
        #expect(m.markers.map(\.id) == [0, 1])
    }

    @Test func sameSecondEventsShareAMarker() {
        let events = [
            event(50.1, .spike, "a"), event(50.2, .spike, "b"), event(50.3, .spike, "a"),
            event(50.4, .spike, "c"), event(50.5, .spike, "d"), event(50.6, .alert, "a"),
            event(51, .spike, "e"),
        ]
        let m = GraphMarkers(window: window, events: events, recordings: [])
        #expect(m.markers.map(\.label) == ["a, b +2", "a", "e"])
        #expect(m.markers[0].detail.split(separator: "\n").count == 5)
        #expect(m.markers[0].detail.hasPrefix("a: 90% CPU"))
    }

    @Test func recordingsAreClippedAndOpenOnesRunToNow() {
        let recordings = [
            RecordingSpan(start: at(-100), end: at(-10)),
            RecordingSpan(start: at(-50), end: at(60)),
            RecordingSpan(start: at(100), end: at(120)),
            RecordingSpan(start: at(250)),
        ]
        let m = GraphMarkers(window: window, events: [MetronEvent](), recordings: recordings)
        #expect(m.spans == [at(0)...at(60), at(100)...at(120), at(250)...at(300)])
    }

    @Test func readsTheEventLogRingBuffer() {
        var log = EventLog()
        log.append([event(5, .spike, "x"), event(6, .spike, "y")])
        let m = GraphMarkers(window: window, events: log.entries.lazy.map(\.event), recordings: [])
        #expect(m.markers.map(\.label) == ["x", "y"])
    }

    @Test func wideGroupsShareAMarkerAtItsNewestEvent() {
        let start = Date(timeIntervalSince1970: 1_768_471_200)
        func event(_ second: Double, _ kind: EventKind, _ name: String) -> MetronEvent {
            MetronEvent(time: start.addingTimeInterval(second), kind: kind, name: name, detail: "d")
        }
        let events = [event(0, .spike, "a"), event(50, .spike, "b"), event(55, .alert, "c"), event(61, .spike, "d")]
        let window = start...start.addingTimeInterval(600)
        let marks = GraphMarkers(window: window, events: events, recordings: [], groupedBy: 60).markers
        #expect(marks.map(\.label) == ["a, b", "c", "d"])
        // Its time is an event's own, so a click finds that record.
        #expect(marks[0].time == start.addingTimeInterval(50))
    }
}
