import Foundation
import Testing
@testable import MetronKit

@Suite struct EventLogTests {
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
