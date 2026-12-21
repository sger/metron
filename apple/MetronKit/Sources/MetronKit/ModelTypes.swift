import Foundation

// Swift conveniences for the records that come from `metron-model`: dates
// instead of milliseconds, defaults, identity and the saved-rules format.

private func date(_ ms: UInt64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1000) }

extension MetronEvent {
    public typealias Kind = EventKind

    public var time: Date { date(timeMs) }

    /// An event the app itself found.
    public init(time: Date, kind: EventKind, pid: Int32? = nil, name: String, detail: String = "") {
        let ms = max(0, (time.timeIntervalSince1970 * 1000).rounded())
        self.init(timeMs: UInt64(ms), kind: kind, pid: pid, name: name, detail: detail)
    }
}

extension Extras {
    /// Neither is read.
    public static let none = Extras(processGpu: false, processNetwork: false)
}

extension AlertRule: Identifiable {
    /// A new rule with an id of its own.
    public init(
        enabled: Bool = true, nameMatch: String, thresholdPct: Double,
        holdSeconds: Double, notify: Bool = false
    ) {
        self.init(
            id: UUID().uuidString, enabled: enabled, nameMatch: nameMatch,
            thresholdPct: thresholdPct, holdSeconds: holdSeconds, notify: notify
        )
    }
}

/// The app saves its rules as JSON. `metron-model` reads the same format.
extension AlertRule: Codable {
    private enum CodingKeys: CodingKey {
        case id, enabled, nameMatch, thresholdPct, holdSeconds, notify
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            id: try c.decode(String.self, forKey: .id),
            enabled: try c.decode(Bool.self, forKey: .enabled),
            nameMatch: try c.decode(String.self, forKey: .nameMatch),
            thresholdPct: try c.decode(Double.self, forKey: .thresholdPct),
            holdSeconds: try c.decode(Double.self, forKey: .holdSeconds),
            notify: try c.decode(Bool.self, forKey: .notify)
        )
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(enabled, forKey: .enabled)
        try c.encode(nameMatch, forKey: .nameMatch)
        try c.encode(thresholdPct, forKey: .thresholdPct)
        try c.encode(holdSeconds, forKey: .holdSeconds)
        try c.encode(notify, forKey: .notify)
    }
}

extension InsightRow: Identifiable {
    public var id: String { name }
    public var peakTime: Date? { peakTimeMs.map(date) }
    public var lastSpike: Date? { lastSpikeMs.map(date) }
}

extension Insights {
    /// Nothing counted yet.
    public static let empty = Insights(sinceMs: nil, rows: [])

    public var since: Date? { sinceMs.map(date) }
}
