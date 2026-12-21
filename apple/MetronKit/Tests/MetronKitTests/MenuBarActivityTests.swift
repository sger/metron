import Foundation
import Testing

@testable import MetronKit

struct MenuBarActivityTests {
    private let start = Date(timeIntervalSince1970: 1_768_471_200)

    private func event(_ second: Double, _ kind: EventKind, _ name: String = "a") -> MetronEvent {
        MetronEvent(time: start.addingTimeInterval(second), kind: kind, name: name, detail: "")
    }

    @Test func keepsTheLastFiveSpikesAndAlerts() {
        var activity = MenuBarActivity()
        let other = activity.note([event(0, .started), event(0, .exited)])
        #expect(!other)
        #expect(activity.recent.isEmpty && activity.attention(at: start) == nil)
        let noted = activity.note([event(1, .spike, "1"), event(1, .started), event(2, .alert, "2")])
        #expect(noted)
        activity.note((3...6).map { event(Double($0), .spike, "\($0)") })
        #expect(activity.recent.map(\.name) == ["6", "5", "4", "3", "2"])
    }

    @Test func attentionFadesAfterFiveMinutes() {
        var activity = MenuBarActivity()
        activity.note([event(0, .spike)])
        #expect(activity.attention(at: start.addingTimeInterval(299)) == .spike)
        #expect(activity.attention(at: start.addingTimeInterval(300)) == nil)
    }

    @Test func anAlertOutranksALaterSpike() {
        var activity = MenuBarActivity()
        activity.note([event(0, .alert)])
        activity.note([event(200, .spike)])
        #expect(activity.attention(at: start.addingTimeInterval(250)) == .alert)
        // The alert has faded, the spike hasn't.
        #expect(activity.attention(at: start.addingTimeInterval(400)) == .spike)
    }

    @Test func lookingClearsTheColourButNotTheList() {
        var activity = MenuBarActivity()
        activity.note([event(0, .alert)])
        activity.markSeen()
        #expect(activity.attention(at: start) == nil)
        #expect(activity.recent.count == 1)
        activity.note([event(1, .spike)])
        #expect(activity.attention(at: start) == .spike)
    }

    @Test func paceFollowsWhoIsLooking() {
        #expect(SamplingPace(liveWindows: true, menuBar: true, recording: true) == .live)
        #expect(SamplingPace(liveWindows: false, menuBar: true, recording: false)?.seconds == 3)
        #expect(SamplingPace(liveWindows: false, menuBar: true, recording: true)?.seconds == 1)
        #expect(SamplingPace(liveWindows: false, menuBar: false, recording: true)?.seconds == 1)
        #expect(SamplingPace(liveWindows: false, menuBar: false, recording: false) == nil)
    }
}
