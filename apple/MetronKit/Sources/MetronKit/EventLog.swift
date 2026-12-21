import Foundation

// The app's list of events. Rust (`metron-model`) finds process starts,
// exits, spikes and alerts; the app adds thermal, frontmost-app and
// recording events.

/// "45 s", "3 m 12 s", "2 h 5 m", "3 d 4 h".
public func duration(_ seconds: Double) -> String {
    let s = Int(max(0, seconds).rounded())
    switch s {
    case ..<60: return "\(s) s"
    case ..<3600: return "\(s / 60) m \(s % 60) s"
    case ..<86400: return "\(s / 3600) h \(s % 3600 / 60) m"
    default: return "\(s / 86400) d \(s % 86400 / 3600) h"
    }
}

/// The newest events, capped at `capacity`. Each gets a sequence number so
/// lists can identify it.
public struct EventLog: Sendable {
    public static let capacity = 2000

    public struct Entry: Identifiable, Sendable, Equatable {
        public let id: Int
        public let event: MetronEvent
    }

    public private(set) var entries = RingBuffer<Entry>(capacity: EventLog.capacity)
    private var nextId = 0

    public init() {}

    public mutating func append(_ events: [MetronEvent]) {
        for event in events {
            entries.append(Entry(id: nextId, event: event))
            nextId += 1
        }
    }

    public mutating func append(_ event: MetronEvent) {
        append([event])
    }
}

extension ProcessInfo.ThermalState {
    /// "Nominal", "Fair", "Serious" or "Critical".
    public var name: String {
        switch self {
        case .nominal: "Nominal"
        case .fair: "Fair"
        case .serious: "Serious"
        case .critical: "Critical"
        @unknown default: "Unknown"
        }
    }
}
