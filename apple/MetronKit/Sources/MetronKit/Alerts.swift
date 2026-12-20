import Foundation

// User-defined CPU alerts: "when processes named X use more than N % CPU
// for S seconds". Pure, so `swift test` covers it; the app adds the event
// to the log and, if asked, posts a notification.

public struct AlertRule: Codable, Sendable, Equatable, Identifiable {
    public var id: UUID
    public var enabled: Bool
    /// A process name, matched without case; `*` matches any run of
    /// characters, so `cargo*` or `*Helper*` match several names.
    public var nameMatch: String
    /// Percent of one core, summed over every matching process.
    public var thresholdPct: Double
    /// How long the sum must stay at or above the threshold.
    public var holdSeconds: Double
    /// Also post a macOS notification when the alert fires.
    public var notify: Bool

    public init(
        id: UUID = UUID(), enabled: Bool = true, nameMatch: String, thresholdPct: Double,
        holdSeconds: Double, notify: Bool = false
    ) {
        self.id = id
        self.enabled = enabled
        self.nameMatch = nameMatch
        self.thresholdPct = thresholdPct
        self.holdSeconds = holdSeconds
        self.notify = notify
    }

    public func matches(_ name: String) -> Bool {
        glob(Array(nameMatch.lowercased()), Array(name.lowercased()))
    }

    /// "cargo above 300 % for 10 s".
    public var summary: String {
        String(format: "%@ above %.0f%% for %.0f s", nameMatch, thresholdPct, holdSeconds)
    }
}

/// `*`-only glob over characters, iterative with backtracking to the last star.
private func glob(_ pattern: [Character], _ text: [Character]) -> Bool {
    var (p, t) = (0, 0)
    var star: Int?
    var resume = 0
    while t < text.count {
        if p < pattern.count, pattern[p] == "*" {
            star = p
            p += 1
            resume = t
        } else if p < pattern.count, pattern[p] == text[t] {
            p += 1
            t += 1
        } else if let s = star {
            p = s + 1
            resume += 1
            t = resume
        } else {
            return false
        }
    }
    while p < pattern.count, pattern[p] == "*" { p += 1 }
    return p == pattern.count
}

/// One alert that fired this tick.
public struct AlertFiring: Sendable, Equatable {
    public let rule: AlertRule
    public let event: MetronEvent
}

/// Tracks, per rule, how long its condition has held. A rule fires once when
/// the condition has held for `holdSeconds`, then re-arms only after the
/// condition clears.
public struct AlertEvaluator: Sendable {
    /// When each rule's condition started holding.
    private var since: [UUID: Date] = [:]
    private var fired: Set<UUID> = []
    /// pattern -> name -> matches; names repeat every tick.
    private var matchCache: [String: [String: Bool]] = [:]

    public init() {}

    public mutating func evaluate(_ s: Snapshot, rules: [AlertRule]) -> [AlertFiring] {
        let time = s.date
        let live = Set(rules.lazy.filter(\.enabled).map(\.id))
        since = since.filter { live.contains($0.key) }
        fired.formIntersection(live)
        let patterns = Set(rules.lazy.filter(\.enabled).map(\.nameMatch))
        matchCache = matchCache.filter { patterns.contains($0.key) }

        var firings: [AlertFiring] = []
        for rule in rules where rule.enabled {
            var total = 0.0
            var byName: [String: Double] = [:]
            for row in s.processes where matches(rule, row.name) {
                guard let cpu = row.cpuPct else { continue } // restricted
                total += cpu
                byName[row.name, default: 0] += cpu
            }
            guard total >= rule.thresholdPct else {
                since[rule.id] = nil
                fired.remove(rule.id)
                continue
            }
            let start = since[rule.id] ?? time
            since[rule.id] = start
            let held = time.timeIntervalSince(start)
            // Held for the whole hold time, counting this tick's interval.
            guard held + s.intervalMs / 1000 >= rule.holdSeconds, !fired.contains(rule.id) else { continue }
            fired.insert(rule.id)
            let top = byName.sorted { $0.value > $1.value }.prefix(3)
                .map { String(format: "%@ %.0f%%", $0.key, $0.value) }
            firings.append(AlertFiring(rule: rule, event: MetronEvent(
                time: time, kind: .alert, name: rule.nameMatch,
                detail: String(format: "%.0f%% CPU for %.0f s (threshold %.0f%%): ", total,
                               held + s.intervalMs / 1000, rule.thresholdPct)
                    + top.joined(separator: ", ")
            )))
        }
        return firings
    }

    private mutating func matches(_ rule: AlertRule, _ name: String) -> Bool {
        if let hit = matchCache[rule.nameMatch]?[name] { return hit }
        let hit = rule.matches(name)
        matchCache[rule.nameMatch, default: [:]][name] = hit
        return hit
    }
}
