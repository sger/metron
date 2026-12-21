import Foundation
import Testing
@testable import MetronKit

/// The Swift side of the `metron-model` records. The logic itself is tested
/// in Rust (`crates/metron-model/tests`).
@Suite struct ModelTypesTests {
    /// Rules saved by 0.1.0; `metron-model` has the same test.
    @Test func readsTheRulesSavedByEarlierVersions() throws {
        let saved = #"[{"enabled":true,"holdSeconds":10,"id":"6F1C2C1E-0D5B-4F0B-9C64-1B8C5F0E7A11","nameMatch":"cargo*","notify":true,"thresholdPct":300}]"#
        let rules = try JSONDecoder().decode([AlertRule].self, from: Data(saved.utf8))
        #expect(rules == [AlertRule(
            id: "6F1C2C1E-0D5B-4F0B-9C64-1B8C5F0E7A11", enabled: true, nameMatch: "cargo*",
            thresholdPct: 300, holdSeconds: 10, notify: true
        )])
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        #expect(String(decoding: try encoder.encode(rules), as: UTF8.self) == saved)
    }

    @Test func newRulesHaveTheirOwnId() {
        let a = AlertRule(nameMatch: "", thresholdPct: 100, holdSeconds: 10)
        let b = AlertRule(nameMatch: "", thresholdPct: 100, holdSeconds: 10)
        #expect(a.id != b.id && a.enabled && !a.notify)
    }

    @Test func eventsKeepMilliseconds() {
        let time = Date(timeIntervalSince1970: 1_768_471_200.123)
        let e = MetronEvent(time: time, kind: .thermal, name: "Thermal")
        #expect(e.timeMs == 1_768_471_200_123)
        #expect(abs(e.time.timeIntervalSince(time)) < 0.001)
    }

    @Test func rulesEventsAndInsightsComeFromRust() throws {
        let sampler = try Sampler(power: false)
        sampler.setAlertRules(rules: [AlertRule(nameMatch: "*", thresholdPct: 0, holdSeconds: 0, notify: true)])
        let tick = try sampler.tick()
        #expect(tick.alerts.map(\.event.name) == ["*"])
        #expect(tick.alerts.first?.event.time == tick.snapshot.date)
        #expect(sampler.insights().since == tick.snapshot.date)
        sampler.resetInsights()
        #expect(sampler.insights() == .empty)
    }
}
