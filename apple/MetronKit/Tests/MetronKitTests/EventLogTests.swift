import Foundation
import Testing
@testable import MetronKit

@Suite struct EventLogTests {
    @Test func firstSnapshotIsTheBaseline() {
        var d = EventDetector()
        // Even a would-be spike is silent: its average equals its CPU %.
        #expect(d.ingest(snapshot(second: 1, [row(1, cpu: 95, start: 1)])).isEmpty)
    }

    @Test func startsAndExitsByPidAndStartTime() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 100, [
            row(1, "launchd", user: "root", cpu: nil),
            row(50, parent: 1, "old", cpu: 0, start: 40_000),
        ]))
        let events = d.ingest(snapshot(second: 101, [
            row(1, "launchd", user: "root", cpu: nil),
            row(60, parent: 1, "new", cpu: 0, start: 100_500),
        ]))
        #expect(events.map(\.kind) == [.exited, .started])
        #expect(events[0].pid == 50 && events[0].name == "old")
        #expect(events[0].detail == "ran 1 m 1 s · dev")
        #expect(events[0].time == Date(timeIntervalSince1970: 101))
        #expect(events[1].pid == 60 && events[1].name == "new")
        #expect(events[1].detail == "parent launchd (1) · dev")
    }

    @Test func reusedPidIsAnExitAndAStart() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 1, [row(9, "first", cpu: 0, start: 500)]))
        let events = d.ingest(snapshot(second: 2, [row(9, "second", cpu: 0, start: 1500)]))
        #expect(events.map(\.kind) == [.exited, .started])
        #expect(events.map(\.name) == ["first", "second"])
    }

    @Test func spikeFiresOnceAndRearmsWhenQuiet() {
        var d = EventDetector()
        func tick(_ s: UInt64, _ cpu: Double, avg: Double) -> [MetronEvent] {
            d.ingest(snapshot(second: s, [row(5, "yes", cpu: cpu, avg: avg, start: 0)]))
        }
        #expect(tick(1, 0, avg: 0).isEmpty)
        let spike = tick(2, 92, avg: 1.5)
        #expect(spike.count == 1)
        #expect(spike[0].kind == .spike && spike[0].pid == 5)
        #expect(spike[0].detail == "92% CPU, 60 s average 1.5%")
        #expect(tick(3, 99, avg: 3).isEmpty) // still busy: no repeat
        #expect(tick(4, 50, avg: 4).isEmpty) // not quiet yet
        #expect(tick(5, 85, avg: 5).isEmpty)
        #expect(tick(6, 10, avg: 5).isEmpty) // quiet: re-armed
        #expect(tick(7, 85, avg: 6).map(\.kind) == [.spike])
    }

    @Test func busyOnAverageIsNotASpike() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 1, [row(5, cpu: 90, avg: 90, start: 0)]))
        #expect(d.ingest(snapshot(second: 2, [row(5, cpu: 95, avg: 25, start: 0)])).isEmpty)
    }

    @Test func restrictedRowsNeverSpike() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 1, [row(1, cpu: nil)]))
        #expect(d.ingest(snapshot(second: 2, [row(1, cpu: nil)])).isEmpty)
    }

    @Test func floodBecomesOneSummaryLine() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 1, []))
        var burst = (0..<30).map { row(Int32(100 + $0), "clang", cpu: 0, start: 1000) }
        burst += (0..<4).map { row(Int32(200 + $0), "ld", cpu: 0, start: 1000) }
        burst += ["a", "b", "c", "d"].enumerated().map { row(Int32(300 + $0), $1, cpu: 0, start: 1000) }
        let started = d.ingest(snapshot(second: 2, burst))
        #expect(started.count == 1)
        #expect(started[0].kind == .started && started[0].pid == nil)
        #expect(started[0].name == "38 processes started")
        #expect(started[0].detail == "clang ×30, ld ×4, a, b, c, …")

        let exited = d.ingest(snapshot(second: 3, []))
        #expect(exited.map(\.name) == ["38 processes exited"])
    }

    @Test func longLivedExitsStayVisibleInAFlood() {
        var d = EventDetector()
        // 30 one-second clang runs and one `yes` that ran for 45 s.
        let churn = (0..<30).map { row(Int32(100 + $0), "clang", cpu: 0, start: 99_000) }
        let yes = row(7, "yes", cpu: 99, start: 55_000)
        _ = d.ingest(snapshot(second: 99, [yes] + churn))
        let events = d.ingest(snapshot(second: 100, []))
        #expect(events.map(\.name) == ["30 more processes exited", "yes"])
        #expect(events[0].pid == nil && events[0].detail == "clang ×30")
        #expect(events[1].pid == 7 && events[1].detail == "ran 45 s · dev")
    }

    @Test func atTheLimitEachProcessIsListed() {
        var d = EventDetector()
        _ = d.ingest(snapshot(second: 1, []))
        let rows = (0..<EventDetector.floodLimit).map { row(Int32($0 + 10), cpu: 0, start: 1000) }
        #expect(d.ingest(snapshot(second: 2, rows)).count == EventDetector.floodLimit)
    }

    @Test func logKeepsTheNewestWithIncreasingIds() {
        var log = EventLog()
        let e = MetronEvent(time: .distantPast, kind: .thermal, name: "Thermal")
        for _ in 0..<(EventLog.capacity + 5) { log.append(e) }
        #expect(log.entries.count == EventLog.capacity)
        #expect(log.entries.first?.id == 5)
        #expect(log.entries.last?.id == EventLog.capacity + 4)
    }

    @Test func durations() {
        #expect(duration(0.4) == "0 s")
        #expect(duration(59) == "59 s")
        #expect(duration(61) == "1 m 1 s")
        #expect(duration(7500) == "2 h 5 m")
        #expect(duration(3 * 86400 + 4 * 3600) == "3 d 4 h")
    }
}
