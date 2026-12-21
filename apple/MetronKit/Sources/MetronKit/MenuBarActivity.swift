import Foundation

/// What the menu-bar item remembers: the last spikes and alerts, and
/// whether one of them still deserves a look.
public struct MenuBarActivity: Equatable, Sendable {
    public enum Attention: Sendable {
        case spike, alert
    }

    /// How long a spike or alert colours the icon.
    public static let attentionLasts: TimeInterval = 300
    /// How many the panel lists.
    public static let listed = 5

    /// Newest first.
    public private(set) var recent: [MetronEvent] = []
    private var lastSpike: Date?
    private var lastAlert: Date?

    public init() {}

    /// Keeps the spikes and alerts among `events`, which are oldest first.
    /// Returns whether there were any.
    @discardableResult
    public mutating func note(_ events: [MetronEvent]) -> Bool {
        let new = events.filter { $0.kind == .spike || $0.kind == .alert }
        guard !new.isEmpty else { return false }
        for event in new {
            if event.kind == .alert { lastAlert = event.time } else { lastSpike = event.time }
        }
        recent = Array((new.reversed() + recent).prefix(Self.listed))
        return true
    }

    /// An alert counts for more than a spike, even a newer one.
    public func attention(at now: Date) -> Attention? {
        func isFresh(_ time: Date?) -> Bool {
            time.map { now.timeIntervalSince($0) < Self.attentionLasts } ?? false
        }
        return isFresh(lastAlert) ? .alert : isFresh(lastSpike) ? .spike : nil
    }

    /// The user opened the panel. The list stays.
    public mutating func markSeen() {
        lastSpike = nil
        lastAlert = nil
    }
}

/// How often to sample, and for whom.
public enum SamplingPace: Equatable, Sendable {
    /// A window shows live figures: everything, once a second.
    case live
    /// Only the menu-bar item, or a CSV recording without a window.
    case background(seconds: Double)

    /// `recording`: a CSV recording runs. It keeps its rate of one row a
    /// second whatever is open. Nil: nobody is looking, so don't sample.
    public init?(liveWindows: Bool, menuBar: Bool, recording: Bool) {
        if liveWindows {
            self = .live
        } else if recording {
            self = .background(seconds: 1)
        } else if menuBar {
            self = .background(seconds: 2)
        } else {
            return nil
        }
    }

    public var seconds: Double {
        switch self {
        case .live: 1
        case .background(let seconds): seconds
        }
    }
}
