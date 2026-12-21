import MetronKit
import SwiftUI

/// Everything that was recorded as one small graph under the others, with a
/// window over the part they show. Drag the window to move it, an edge to
/// show more or less, or click where it should go.
struct TimelineStrip: View {
    let model: TimelineModel
    /// What the pointer holds since it was pressed, and the range then.
    @State private var held: (grip: TimelineRange.Grip, range: TimelineRange, from: CGFloat)?
    @FocusState private var isFocused: Bool

    static let height: CGFloat = 30
    /// Ends where the plots above it end, before their axis labels.
    static let trailing: CGFloat = 44

    var body: some View {
        Group {
            if let overview = model.overview {
                GeometryReader { geo in
                    let place = StripPlace(span: overview.span, width: geo.size.width)
                    ZStack(alignment: .topLeading) {
                        StripGraph(overview: overview, width: geo.size.width)
                        StripWindow(model: model, place: place, isFocused: isFocused)
                    }
                    .contentShape(Rectangle())
                    .gesture(drag(place))
                }
                .focusable()
                .focusEffectDisabled()
                .focused($isFocused)
                .onKeyPress(.leftArrow) { nudge(-0.1) }
                .onKeyPress(.rightArrow) { nudge(0.1) }
                .accessibilityElement()
                .accessibilityLabel("Visible part of the history")
                .accessibilityValue(model.range.label(now: model.now))
                .accessibilityAdjustableAction { direction in
                    Task { await model.move(direction == .increment ? 1 : -1) }
                }
                .help("Drag the window to another time, or its edges to show more or less")
            } else {
                Color.clear
            }
        }
        .frame(height: Self.height)
        .padding(.trailing, Self.trailing)
    }

    private func drag(_ place: StripPlace) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { drag in
                let held = held ?? take(drag.startLocation.x, place)
                self.held = held
                let seconds = place.seconds(drag.location.x - held.from)
                Task { await model.drag(held.grip, by: seconds, since: held.range) }
            }
            .onEnded { _ in held = nil }
    }

    /// Beside the window, a click moves its middle there, and dragging goes
    /// on from that place.
    private func take(_ x: CGFloat, _ place: StripPlace) -> (TimelineRange.Grip, TimelineRange, CGFloat) {
        if let grip = place.grip(at: x, of: model.range) { return (grip, model.range, x) }
        return (.window, model.centered(on: place.time(x)), x)
    }

    private func nudge(_ share: Double) -> KeyPress.Result {
        let range = model.range
        Task { await model.drag(.window, by: range.length * share, since: range) }
        return .handled
    }
}

/// Times and places in the strip.
struct StripPlace: Equatable {
    let span: ClosedRange<Date>
    let width: CGFloat

    /// An hour of a week would be too thin to see and to hold.
    static let narrowest: CGFloat = 10
    /// How far beside an edge the pointer still holds it.
    static let reach: CGFloat = 7

    private var length: TimeInterval { max(span.upperBound.timeIntervalSince(span.lowerBound), 1) }

    func x(_ time: Date) -> CGFloat {
        let share = time.timeIntervalSince(span.lowerBound) / length
        return width * min(max(share, 0), 1)
    }

    func time(_ x: CGFloat) -> Date { span.lowerBound.addingTimeInterval(seconds(x)) }
    func seconds(_ points: CGFloat) -> TimeInterval { width > 0 ? length * points / width : 0 }

    func window(_ range: TimelineRange) -> ClosedRange<CGFloat> {
        let (low, high) = (x(range.from), x(range.to))
        guard high - low < Self.narrowest else { return low...high }
        let start = min(max((low + high - Self.narrowest) / 2, 0), max(width - Self.narrowest, 0))
        return start...start + Self.narrowest
    }

    /// What a press at `x` holds; nil beside the window. The edges are held
    /// mostly from outside, so a narrow window can still be moved.
    func grip(at x: CGFloat, of range: TimelineRange) -> TimelineRange.Grip? {
        let window = window(range)
        let inside = min(Self.reach, (window.upperBound - window.lowerBound) / 4)
        if window.lowerBound - Self.reach..<window.lowerBound + inside ~= x { return .start }
        if window.upperBound - inside..<window.upperBound + Self.reach ~= x { return .end }
        return window.contains(x) ? .window : nil
    }
}

/// The graph itself. It depends only on what was read, so moving the window
/// doesn't draw it again.
private struct StripGraph: View {
    let overview: TimelineModel.Overview
    let width: CGFloat

    var body: some View {
        let place = StripPlace(span: overview.span, width: width)
        ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: 4).fill(.quaternary.opacity(0.35))
            StripShape(overview: overview, place: place, part: .gaps).fill(.gray.opacity(0.2))
            StripShape(overview: overview, place: place, part: .peaks).fill(TierStyle.total.opacity(0.18))
            StripShape(overview: overview, place: place, part: .load).fill(TierStyle.total.opacity(0.45))
            ForEach(days, id: \.self) { day in
                Rectangle().fill(.separator).frame(width: 1).offset(x: place.x(day))
                Text(day.formatted(.dateTime.weekday(.abbreviated)))
                    .font(.system(size: 9))
                    .foregroundStyle(.secondary)
                    .fixedSize()
                    .offset(x: place.x(day) + 4, y: 1)
            }
        }
        .clipShape(.rect(cornerRadius: 4))
    }

    /// Midnights with room for their name.
    private var days: [Date] {
        let place = StripPlace(span: overview.span, width: width)
        guard place.seconds(30) < 86_400 else { return [] }
        let midnight = DateComponents(hour: 0, minute: 0, second: 0)
        var days: [Date] = []
        Calendar.current.enumerateDates(
            startingAfter: overview.span.lowerBound, matching: midnight, matchingPolicy: .nextTime
        ) { day, _, stop in
            guard let day, day < overview.span.upperBound, days.count < 10 else { return stop = true }
            if width - place.x(day) > 30 { days.append(day) }
        }
        return days
    }
}

/// All of one kind as a single shape: a wide `Canvas` leaks on macOS 27, and
/// Swift Charts costs far more.
private struct StripShape: Shape {
    enum Part {
        case load, peaks, gaps
    }

    let overview: TimelineModel.Overview
    let place: StripPlace
    let part: Part

    nonisolated func path(in rect: CGRect) -> Path {
        var path = Path()
        if part == .gaps {
            for gap in overview.view.gaps {
                let (from, to) = (place.x(Date(ms: gap.fromMs)), place.x(Date(ms: gap.toMs)))
                path.addRect(CGRect(x: from, y: 0, width: to - from, height: rect.height))
            }
            return path
        }
        var last: (segment: UInt32, x: CGFloat)?
        func close() {
            guard let last else { return }
            path.addLine(to: CGPoint(x: last.x, y: rect.height))
            path.closeSubpath()
        }
        for p in overview.view.points {
            let load = part == .load ? p.cpuPct.avg : p.cpuPct.max
            let x = place.x(Date(ms: p.timeMs))
            if last?.segment != p.segment {
                close()
                path.move(to: CGPoint(x: x, y: rect.height))
            }
            path.addLine(to: CGPoint(x: x, y: rect.height * (1 - min(max(load / overview.top, 0), 1))))
            last = (p.segment, x)
        }
        close()
        return path
    }
}

/// The bright window over what the graphs show. It reads the range itself,
/// so while it is dragged nothing else changes.
private struct StripWindow: View {
    let model: TimelineModel
    let place: StripPlace
    let isFocused: Bool

    var body: some View {
        let window = place.window(model.range)
        let width = window.upperBound - window.lowerBound
        ZStack(alignment: .topLeading) {
            Group {
                Rectangle().frame(width: window.lowerBound)
                Rectangle().frame(width: max(place.width - window.upperBound, 0)).offset(x: window.upperBound)
            }
            .foregroundStyle(Color(nsColor: .windowBackgroundColor).opacity(0.55))
            RoundedRectangle(cornerRadius: 4)
                .fill(Color.accentColor.opacity(0.12))
                .strokeBorder(Color.accentColor, lineWidth: isFocused ? 2.5 : 1.5)
                .frame(width: width)
                .offset(x: window.lowerBound)
            if width >= 30 {
                handle.offset(x: window.lowerBound + 4)
                handle.offset(x: window.upperBound - 7)
            }
        }
    }

    private var handle: some View {
        Capsule().fill(Color.accentColor).frame(width: 3, height: 12).padding(.vertical, (TimelineStrip.height - 12) / 2)
    }
}
