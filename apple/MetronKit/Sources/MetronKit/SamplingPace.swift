/// How often to sample, and for whom.
public enum SamplingPace: Equatable, Sendable {
    /// A window shows live figures: everything, once a second.
    case live
    /// A window nobody can see, the menu-bar item, or a CSV recording.
    case background(seconds: Double)

    /// `visible`: a window with live figures can be seen, at least in part.
    /// `hidden`: there is one, but it is minimised, covered or on another
    /// Space; events, alerts and the graph's line go on.
    /// `panel`: the menu-bar item's panel is open.
    /// `recording`: a CSV recording runs. It keeps its rate of one row a
    /// second whatever is open. Nil: nobody is looking, so don't sample.
    public init?(visible: Bool, hidden: Bool, panel: Bool = false, menuBar: Bool, recording: Bool) {
        if visible {
            self = .live
        } else if recording || panel {
            self = .background(seconds: 1)
        } else if hidden || menuBar {
            self = .background(seconds: 3)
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

/// When the next sample is due. Samples stay on a fixed grid, so that the
/// interval doesn't drift by the time each one takes.
public struct TickSchedule: Sendable {
    /// Somebody just started looking: don't let them wait for the grid. A
    /// shorter interval would make the figures jumpy.
    public static let soon: Double = 0.5

    private var last: ContinuousClock.Instant
    private var isHurried = false

    /// `start`: when the interval of the first sample begins.
    public init(start: ContinuousClock.Instant) { last = start }

    public mutating func hurry() { isHurried = true }

    public func due(every seconds: Double) -> ContinuousClock.Instant {
        last + .seconds(isHurried ? min(Self.soon, seconds) : seconds)
    }

    /// The sample is being taken. One that comes much too late, after the
    /// Mac slept, starts a new grid: the missed ones aren't made up for.
    public mutating func ticked(at now: ContinuousClock.Instant, every seconds: Double) {
        let due = due(every: seconds)
        last = isHurried || now - due >= .seconds(seconds) ? now : due
        isHurried = false
    }
}
