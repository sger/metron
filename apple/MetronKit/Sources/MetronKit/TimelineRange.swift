import Foundation

/// The stretch of history the Timeline shows, and how it moves.
public struct TimelineRange: Equatable, Sendable {
    public enum Span: Int, CaseIterable, Sendable {
        case hour = 3600
        case day = 86_400
        case week = 604_800

        public var seconds: TimeInterval { TimeInterval(rawValue) }
        public var name: String {
            switch self {
            case .hour: "1 hour"
            case .day: "24 hours"
            case .week: "7 days"
            }
        }
    }

    public var from: Date
    public var to: Date
    /// Ends now, and moves along with it.
    public private(set) var follows: Bool

    /// Shorter than this there is nothing to see: 30 samples.
    public static let shortest: TimeInterval = 60

    public init(_ span: Span, endingAt now: Date) {
        self.init(from: now.addingTimeInterval(-span.seconds), to: now, follows: true)
    }

    /// Part of the history, or a whole recording.
    public init(from: Date, to: Date) {
        self.init(from: from, to: to, follows: false)
    }

    private init(from: Date, to: Date, follows: Bool) {
        self.from = from
        self.to = max(to, from.addingTimeInterval(Self.shortest))
        self.follows = follows
    }

    public var length: TimeInterval { to.timeIntervalSince(from) }

    /// The span with exactly this length, if there is one.
    public var span: Span? { Span.allCases.first { abs($0.seconds - length) < 0.01 } }

    /// The same length, ending now.
    public func endingNow(_ now: Date) -> TimelineRange {
        TimelineRange(from: now.addingTimeInterval(-length), to: now, follows: true)
    }

    /// Its own length earlier or later. It never goes past `limit` (now, or a
    /// recording's end); reaching now, it follows it.
    public func moved(_ steps: Int, limit: Date, following: Bool = true) -> TimelineRange {
        let to = to.addingTimeInterval(length * Double(steps))
        guard to < limit else {
            return TimelineRange(from: limit.addingTimeInterval(-length), to: limit, follows: following)
        }
        return TimelineRange(from: to.addingTimeInterval(-length), to: to, follows: false)
    }

    /// Shows `factor` times as much time, with the moment at `share` (0 is the
    /// left edge, 1 the right one) staying where it is. The history has no
    /// `earliest`, only a longest span; a recording never shows more than
    /// itself.
    public func zoomed(by factor: Double, at share: Double, limit: Date, earliest: Date? = nil) -> TimelineRange {
        let longest = earliest.map { limit.timeIntervalSince($0) } ?? max(Span.week.seconds, length)
        let new = min(max(length * factor, Self.shortest), max(longest, Self.shortest))
        guard abs(new - length) > 0.001 else { return self }
        var from = from.addingTimeInterval((length - new) * min(max(share, 0), 1))
        if let earliest, from < earliest { from = earliest }
        let to = from.addingTimeInterval(new)
        guard to < limit else {
            return TimelineRange(from: limit.addingTimeInterval(-new), to: limit, follows: earliest == nil)
        }
        return TimelineRange(from: from, to: to, follows: false)
    }

    /// What of the range the user drags in the overview strip.
    public enum Grip: Sendable {
        case window, start, end
    }

    /// The range after its window or one edge was dragged by `seconds`. It
    /// stays between `earliest` and `limit`, and follows now when it ends
    /// there, unless `following` is false (a recording's end).
    public func dragged(
        _ grip: Grip, by seconds: TimeInterval, earliest: Date, limit: Date, following: Bool = true
    ) -> TimelineRange {
        var (from, to) = (from, to)
        switch grip {
        case .window:
            to = min(max(to.addingTimeInterval(seconds), earliest.addingTimeInterval(length)), limit)
            from = to.addingTimeInterval(-length)
        case .start:
            from = max(from.addingTimeInterval(seconds), min(earliest, from))
            from = min(from, to.addingTimeInterval(-Self.shortest))
        case .end:
            to = max(to.addingTimeInterval(seconds), from.addingTimeInterval(Self.shortest))
            to = min(to, max(limit, from.addingTimeInterval(Self.shortest)))
        }
        // Now has moved on since a range that follows it was read, so its end
        // counts as now until it is dragged back.
        let stays = follows && (grip == .start || seconds >= 0)
        return TimelineRange(from: from, to: to, follows: following && (stays || to >= limit))
    }

    /// The same length with `time` in its middle.
    public func centered(on time: Date, earliest: Date, limit: Date, following: Bool = true) -> TimelineRange {
        let middle = from.addingTimeInterval(length / 2)
        return dragged(.window, by: time.timeIntervalSince(middle), earliest: earliest, limit: limit, following: following)
    }

    /// How often a range that follows now is worth reading again: a point of
    /// its graph is this wide, but the recorder writes no faster than this.
    public var refreshSeconds: Double { length <= Span.hour.seconds * 3 ? 5 : 60 }

    /// Two ends of a drag as whole minutes inside the range, because the
    /// per-process totals are kept by the minute.
    public func selection(_ a: Date, _ b: Date) -> ClosedRange<Date> {
        let minute = 60.0
        let low = max(min(a, b), from).timeIntervalSince1970
        let high = min(max(a, b), to).timeIntervalSince1970
        let start = (low / minute).rounded(.down) * minute
        let end = max((high / minute).rounded(.up) * minute, start + minute)
        return Date(timeIntervalSince1970: start)...Date(timeIntervalSince1970: end)
    }

    /// "Today 10:00 – 11:00", "Yesterday 23:30 – Today 0:30", "14 Jan 10:00 –
    /// 21 Jan 10:00", with the user's own clock and date order.
    public static func label(_ from: Date, _ to: Date, now: Date, calendar: Calendar = .current) -> String {
        let start = "\(day(from, now: now, calendar: calendar)) \(clock(from))"
        let sameDay = calendar.isDate(from, inSameDayAs: to)
        let end = sameDay ? clock(to) : "\(day(to, now: now, calendar: calendar)) \(clock(to))"
        return "\(start) – \(end)"
    }

    /// "Today 10:00:42".
    public static func label(_ time: Date, seconds: Bool = true, now: Date, calendar: Calendar = .current) -> String {
        "\(day(time, now: now, calendar: calendar)) \(seconds ? time.formatted(date: .omitted, time: .standard) : clock(time))"
    }

    public func label(now: Date, calendar: Calendar = .current) -> String {
        Self.label(from, to, now: now, calendar: calendar)
    }

    private static func clock(_ time: Date) -> String {
        time.formatted(date: .omitted, time: .shortened)
    }

    private static func day(_ time: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(time, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now),
            calendar.isDate(time, inSameDayAs: yesterday) {
            return "Yesterday"
        }
        return time.formatted(.dateTime.day().month(.abbreviated))
    }
}
