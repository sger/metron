import Foundation
import Testing
@testable import MetronKit

@Suite struct InsightsTests {
    @Test func cpuSecondsPeakStartsExitsAndSpikes() {
        var i = Insights()
        // Two "clang" processes together, one restricted "launchd".
        i.ingest(snapshot(second: 100, [row(1, "clang", cpu: 50, start: 1), row(2, "clang", cpu: 30, start: 2),
                                        row(3, "launchd", cpu: nil)]), events: [])
        i.ingest(snapshot(second: 101, [row(1, "clang", cpu: 100, start: 1), row(3, "launchd", cpu: nil),
                                        row(4, "ld", cpu: 10, start: 4)]), events: [
            MetronEvent(time: Date(timeIntervalSince1970: 101), kind: .spike, pid: 1, name: "clang"),
        ])
        let clang = i.rows["clang"]!
        #expect(abs(clang.cpuSeconds - 1.8) < 1e-9) // 0.8 s + 1.0 s
        #expect(clang.peakCpuPct == 100)
        #expect(clang.peakTime == Date(timeIntervalSince1970: 101))
        #expect(clang.spikes == 1)
        #expect(clang.exits == 1)
        // The first snapshot is the baseline: nothing "started" in it.
        #expect(clang.starts == 0)
        #expect(i.rows["ld"]?.starts == 1)
        #expect(i.rows["launchd"] == nil) // restricted, no CPU, no churn
        #expect(i.since == Date(timeIntervalSince1970: 100))
    }

    @Test func resetStartsOver() {
        var i = Insights()
        i.ingest(snapshot(second: 1, [row(1, "a", cpu: 50, start: 1)]), events: [])
        i.reset()
        #expect(i.rows.isEmpty && i.since == nil)
        // A new baseline: the next snapshot doesn't count everyone as started.
        i.ingest(snapshot(second: 2, [row(1, "a", cpu: 50, start: 1)]), events: [])
        #expect(i.rows["a"]?.starts == 0)
        #expect(i.since == Date(timeIntervalSince1970: 2))
    }
}

@Suite struct AlertTests {
    func rule(_ name: String, _ pct: Double, hold: Double = 3) -> AlertRule {
        AlertRule(nameMatch: name, thresholdPct: pct, holdSeconds: hold)
    }

    @Test func wildcardsMatchWithoutCase() {
        #expect(rule("cargo", 1).matches("Cargo"))
        #expect(!rule("cargo", 1).matches("cargo-clippy"))
        #expect(rule("cargo*", 1).matches("cargo-clippy"))
        #expect(rule("*helper*", 1).matches("Google Chrome Helper (Renderer)"))
        #expect(rule("a*b*c", 1).matches("aXbYbZc"))
        #expect(!rule("a*b*c", 1).matches("aXbY"))
        #expect(rule("*", 1).matches(""))
    }

    @Test func firesOnceAfterHoldThenReArms() {
        var e = AlertEvaluator()
        let rules = [rule("yes", 80, hold: 3)]
        func tick(_ s: UInt64, _ cpu: Double) -> Int {
            e.evaluate(snapshot(second: s, [row(1, "yes", cpu: cpu)]), rules: rules).count
        }
        #expect(tick(1, 100) == 0) // held 1 s
        #expect(tick(2, 100) == 0) // 2 s
        #expect(tick(3, 100) == 1) // 3 s: fires
        #expect(tick(4, 100) == 0) // still above: once only
        #expect(tick(5, 10) == 0) // clears and re-arms
        #expect(tick(6, 100) == 0)
        #expect(tick(7, 100) == 0)
        #expect(tick(8, 100) == 1)
    }

    @Test func zeroHoldFiresOnTheFirstTick() {
        var e = AlertEvaluator()
        let f = e.evaluate(snapshot(second: 1, [row(1, "yes", cpu: 90)]), rules: [rule("yes", 80, hold: 0)])
        #expect(f.count == 1)
        #expect(f[0].event.kind == .alert)
        #expect(f[0].event.name == "yes")
    }

    @Test func sumsMatchingProcessesAndIgnoresRestricted() {
        var e = AlertEvaluator()
        let rules = [rule("clang*", 150, hold: 0)]
        let rows = [row(1, "clang", cpu: 80), row(2, "clang++", cpu: 80), row(3, "clang", cpu: nil),
                    row(4, "ld", cpu: 500)]
        let f = e.evaluate(snapshot(second: 1, rows), rules: rules)
        #expect(f.count == 1)
        #expect(f[0].event.detail.hasPrefix("160% CPU"))
        #expect(f[0].event.detail.contains("clang 80%"))
        #expect(!f[0].event.detail.contains("ld 500%"))
    }

    @Test func disabledAndRemovedRulesForgetTheirState() {
        var e = AlertEvaluator()
        var r = rule("yes", 50, hold: 2)
        _ = e.evaluate(snapshot(second: 1, [row(1, "yes", cpu: 100)]), rules: [r])
        r.enabled = false
        #expect(e.evaluate(snapshot(second: 2, [row(1, "yes", cpu: 100)]), rules: [r]).isEmpty)
        r.enabled = true
        // Counting starts over: one tick isn't the 2 s hold.
        #expect(e.evaluate(snapshot(second: 3, [row(1, "yes", cpu: 100)]), rules: [r]).isEmpty)
        #expect(e.evaluate(snapshot(second: 4, [row(1, "yes", cpu: 100)]), rules: [r]).count == 1)
    }

    @Test func rulesRoundTripThroughJSON() throws {
        let rules = [rule("cargo", 300, hold: 10)]
        let data = try JSONEncoder().encode(rules)
        #expect(try JSONDecoder().decode([AlertRule].self, from: data) == rules)
        #expect(rules[0].summary == "cargo above 300% for 10 s")
    }
}
