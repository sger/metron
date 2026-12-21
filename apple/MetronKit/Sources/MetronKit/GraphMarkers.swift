import Foundation

// What the history graph draws over its lines: CPU spikes and alerts as
// thin marks at their time, and recordings as shaded spans. Pure, so
// `swift test` covers it.

/// One recording session; `end` is nil while it is still running.
public struct RecordingSpan: Sendable, Equatable {
    public var start: Date
    public var end: Date?

    public init(start: Date, end: Date? = nil) {
        self.start = start
        self.end = end
    }
}

public struct GraphMarker: Sendable, Equatable, Identifiable {
    public enum Kind: Sendable, Equatable {
        case spike, alert
    }

    public let id: Int
    public let time: Date
    public let kind: Kind
    /// The process names: "cargo", "cargo, rustc", "cargo, rustc +3".
    public let label: String
    /// Every name in it: processes for spikes, the rule's pattern for alerts.
    public let names: [String]
    /// One line per event, for the tooltip.
    public let detail: String
}

/// Where a marker's events fall: the same kind in the same stretch of time.
private struct Slot: Hashable {
    let kind: GraphMarker.Kind
    let number: Double
}

public struct GraphMarkers: Sendable, Equatable {
    /// Oldest first. Events of one kind in the same second share a marker.
    public private(set) var markers: [GraphMarker] = []
    /// Recordings clipped to the window; an open one runs to its end.
    public private(set) var spans: [ClosedRange<Date>] = []

    /// More names than this in one marker become "+N".
    static let namesShown = 2

    public init() {}

    /// `events` oldest first, as the event log keeps them; only the tail
    /// inside `window` is read. Events of one kind share a marker when they
    /// fall into the same `seconds`: one for the live graph, more when a
    /// point of the graph covers more.
    public init(
        window: ClosedRange<Date>,
        events: some BidirectionalCollection<MetronEvent>,
        recordings: [RecordingSpan],
        groupedBy seconds: TimeInterval = 1
    ) {
        var slots: [Slot: Int] = [:]
        var groups: [(time: Date, kind: GraphMarker.Kind, events: [MetronEvent])] = []
        for event in events.reversed() {
            if event.time < window.lowerBound { break }
            guard event.time <= window.upperBound else { continue }
            let kind: GraphMarker.Kind
            switch event.kind {
            case .spike: kind = .spike
            case .alert: kind = .alert
            default: continue
            }
            let slot = Slot(kind: kind, number: (event.time.timeIntervalSince1970 / seconds).rounded(.down))
            if let i = slots[slot] {
                groups[i].events.append(event)
            } else {
                slots[slot] = groups.count
                groups.append((event.time, kind, [event]))
            }
        }
        markers = groups.reversed().enumerated().map { i, group in
            let events = Array(group.events.reversed())
            var names: [String] = []
            for e in events where !names.contains(e.name) { names.append(e.name) }
            var label = names.prefix(Self.namesShown).joined(separator: ", ")
            if names.count > Self.namesShown { label += " +\(names.count - Self.namesShown)" }
            return GraphMarker(
                id: i, time: group.time, kind: group.kind, label: label, names: names,
                detail: events.map { "\($0.name): \($0.detail)" }.joined(separator: "\n")
            )
        }
        spans = recordings.compactMap { r in
            let start = max(r.start, window.lowerBound)
            let end = min(r.end ?? window.upperBound, window.upperBound)
            return start < end ? start...end : nil
        }
    }
}
