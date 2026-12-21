import AppKit
import Charts
import MetronKit
import SwiftUI
import UniformTypeIdentifiers

/// The Timeline window: the recorded history as a graph, and below it one
/// moment or the totals of a stretch.
struct TimelineScreen: View {
    let model: TimelineModel
    @FocusState private var graphFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            TimelineBar(model: model)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            Divider()
            if let error = model.error { TimelineError(text: error) { model.dismissError() } }
            if model.isEmpty {
                NothingRecorded().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VSplitView {
                    graphs
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .frame(minHeight: 200, idealHeight: 280, maxHeight: 460)
                    TimelineDetail(model: model)
                        .frame(maxWidth: .infinity, minHeight: 160, maxHeight: .infinity)
                }
            }
        }
        .task { await model.follow() }
    }

    @ViewBuilder private var graphs: some View {
        if let graph = model.graph {
            TimelineGraphs(model: model, graph: graph, range: model.shownRange)
                .focusable()
                .focusEffectDisabled()
                .focused($graphFocused)
                .onKeyPress(.leftArrow) { step(false) }
                .onKeyPress(.rightArrow) { step(true) }
                .onKeyPress(.escape) {
                    Task { await model.clearSelection() }
                    return .handled
                }
                .modifier(FocusOnSelection(model: model, focused: $graphFocused))
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func step(_ forward: Bool) -> KeyPress.Result {
        guard case .moment = model.selection else { return .ignored }
        Task { await model.step(forward: forward) }
        return .handled
    }
}

/// The arrow keys work as soon as something is selected. A modifier of its
/// own, so that a new selection doesn't draw the graphs again.
private struct FocusOnSelection: ViewModifier {
    let model: TimelineModel
    let focused: FocusState<Bool>.Binding

    func body(content: Content) -> some View {
        content.onChange(of: model.selection) { focused.wrappedValue = true }
    }
}

// MARK: Controls

private struct TimelineBar: View {
    let model: TimelineModel

    var body: some View {
        HStack(spacing: 10) {
            if let recording = model.recording {
                Button("Back to History", systemImage: "chevron.left") { run { await model.closeRecording() } }
                Text(recording.lastPathComponent).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
                Button("Whole Recording") { run { await model.showAll() } }
                    .disabled(!model.canMoveEarlier && !model.canMoveLater)
            } else {
                Picker("Range", selection: span) {
                    ForEach(TimelineRange.Span.allCases, id: \.self) { Text($0.name).tag(Optional($0)) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            Spacer()
            Button("Earlier", systemImage: "chevron.left") { run { await model.move(-1) } }
                .labelStyle(.iconOnly)
                .disabled(!model.canMoveEarlier)
                .help("Earlier")
            Text(model.range.label(now: model.now))
                .monospacedDigit()
                .lineLimit(1)
                .accessibilityIdentifier("timeline-range")
            Button("Later", systemImage: "chevron.right") { run { await model.move(1) } }
                .labelStyle(.iconOnly)
                .disabled(!model.canMoveLater)
                .help("Later")
            Spacer()
            if model.recording == nil {
                Button("Now") { run { await model.goToNow() } }
                    .disabled(model.range.follows)
                    .help("Show the latest records and keep up with them")
            }
            Button("Open Recording…") { openRecording() }
                .help("Open a CSV file from the Record button or `metron record`")
        }
    }

    private var span: Binding<TimelineRange.Span?> {
        Binding(
            get: { model.range.span },
            set: { span in if let span { run { await model.show(span) } } }
        )
    }

    private func openRecording() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.commaSeparatedText]
        panel.message = "Choose a recording. Its “-procs” file is found by itself."
        let recordings = URL.documentsDirectory.appending(path: "Metron")
        if FileManager.default.fileExists(atPath: recordings.path) { panel.directoryURL = recordings }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        run { await model.open(recording: url) }
    }

    private func run(_ action: @escaping @MainActor () async -> Void) {
        Task { await action() }
    }
}

private struct TimelineError: View {
    let text: String
    let dismiss: () -> Void

    var body: some View {
        HStack {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            Text(text).lineLimit(2)
            Spacer()
            Button("Dismiss", systemImage: "xmark", action: dismiss)
                .labelStyle(.iconOnly)
                .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.orange.opacity(0.12))
    }
}

private struct NothingRecorded: View {
    @Environment(\.openSettings) private var openSettings
    @AppStorage(SettingsTab.key) private var tab = SettingsTab.alerts

    var body: some View {
        ContentUnavailableView {
            Label("Nothing recorded yet", systemImage: "clock.arrow.circlepath")
        } description: {
            Text("Turn on background recording and Metron keeps the last 7 days, also while it is closed.")
        } actions: {
            Button("Recording Settings…") {
                tab = .recording
                openSettings()
            }
        }
    }
}

// MARK: Graphs

/// The load graph and the power graph under it, on the same time axis.
private struct TimelineGraphs: View {
    let model: TimelineModel
    let graph: HistoryView
    let range: TimelineRange

    var body: some View {
        let data = TimelineData(graph, range)
        let marks = GraphMarkers(
            window: range.from...range.to, events: graph.events, recordings: [],
            groupedBy: range.length / 300
        )
        VStack(alignment: .leading, spacing: 4) {
            TimelineLegend(tiers: graph.tiers, hasPressure: !data.pressure.isEmpty)
            LoadChart(data: data, markers: marks.markers) { proxy in
                TimelineOverlay(model: model, proxy: proxy, markers: marks.markers, showsDay: range.length > 86_400)
            }
            if !data.power.isEmpty {
                PowerChart(data: data) { proxy in
                    TimelineOverlay(model: model, proxy: proxy, markers: [], showsDay: false)
                }
                .frame(height: 64)
            }
        }
        .overlay {
            if graph.points.isEmpty {
                VStack(spacing: 6) {
                    Text("Nothing was recorded in this time").foregroundStyle(.secondary)
                    Button("Go to the Last Record") { Task { await model.goToLastRecord() } }
                }
            }
        }
    }
}

private struct LoadChart<Overlay: View>: View {
    let data: TimelineData
    let markers: [GraphMarker]
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    var body: some View {
        Chart {
            GapMarks(gaps: data.gaps)
            // From the average up to the peak: short spikes stay visible
            // however much time one point covers.
            ForEach(data.peaks) { p in
                AreaMark(
                    x: .value("Time", p.time), yStart: .value("Average", p.low), yEnd: .value("Peak", p.value),
                    series: .value("Series", p.series)
                )
                .foregroundStyle(TierStyle.total.opacity(0.14))
            }
            LineMarks(points: data.pressure, color: TierStyle.memory, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, dash: [1, 3]))
            ForEach(data.tiers.indices, id: \.self) { i in
                LineMarks(points: data.tiers[i], color: TierStyle.color(i), style: StrokeStyle(lineWidth: 1.5))
            }
            LineMarks(points: data.total, color: TierStyle.total, style: StrokeStyle(lineWidth: 2))
            ForEach(markers) { m in
                RuleMark(x: .value("Time", m.time))
                    .foregroundStyle(m.kind.color.opacity(0.6))
                    .lineStyle(StrokeStyle(lineWidth: 1))
            }
        }
        .chartYScale(domain: 0...100)
        .modifier(TimelineAxes(data: data, unit: "%", values: [50, 100], showsTimes: data.power.isEmpty))
        .chartOverlay { overlay($0) }
        .accessibilityLabel("Recorded CPU, tier load and memory pressure")
        .accessibilityIdentifier("timeline-graph")
    }
}

private struct PowerChart<Overlay: View>: View {
    let data: TimelineData
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    var body: some View {
        Chart {
            GapMarks(gaps: data.gaps)
            ForEach(data.powerPeaks) { p in
                AreaMark(
                    x: .value("Time", p.time), yStart: .value("Average", p.low), yEnd: .value("Peak", p.value),
                    series: .value("Series", p.series)
                )
                .foregroundStyle(.orange.opacity(0.18))
            }
            LineMarks(points: data.power, color: .orange, style: StrokeStyle(lineWidth: 1.5))
        }
        .chartYScale(domain: 0...data.maxWatts)
        .modifier(TimelineAxes(data: data, unit: " W", values: [data.maxWatts], showsTimes: true))
        .chartOverlay { overlay($0) }
        .accessibilityLabel("Recorded chip power")
    }
}

private struct GapMarks: ChartContent {
    let gaps: [ClosedRange<Date>]

    var body: some ChartContent {
        ForEach(gaps, id: \.lowerBound) { gap in
            RectangleMark(xStart: .value("From", gap.lowerBound), xEnd: .value("To", gap.upperBound))
                .foregroundStyle(.gray.opacity(0.16))
        }
    }
}

private struct LineMarks: ChartContent {
    let points: [TimelineData.Point]
    let color: Color
    let style: StrokeStyle

    var body: some ChartContent {
        ForEach(points) { p in
            LineMark(x: .value("Time", p.time), y: .value("Value", p.value), series: .value("Series", p.series))
                .foregroundStyle(color)
                .lineStyle(style)
            if p.isAlone {
                PointMark(x: .value("Time", p.time), y: .value("Value", p.value))
                    .foregroundStyle(color)
                    .symbolSize(8)
            }
        }
    }
}

/// Both graphs share these, and the labels have a fixed width: that keeps
/// their plots exactly on top of each other.
private struct TimelineAxes: ViewModifier {
    let data: TimelineData
    let unit: String
    let values: [Double]
    let showsTimes: Bool

    func body(content: Content) -> some View {
        content
            .chartXScale(domain: data.window)
            .chartXAxis {
                AxisMarks(values: .automatic(desiredCount: 8)) { value in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3]))
                    if showsTimes, let time = value.as(Date.self) {
                        AxisValueLabel { Text(label(time)).font(.caption2) }
                    }
                }
            }
            .chartYAxis {
                AxisMarks(position: .trailing, values: values) { value in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                    AxisValueLabel {
                        if let v = value.as(Double.self) {
                            Text("\(Int(v))\(unit)").font(.caption2).frame(width: 34, alignment: .leading)
                        }
                    }
                }
            }
            .chartLegend(.hidden)
            .transaction { $0.animation = nil }
    }

    private func label(_ time: Date) -> String {
        let days = data.window.upperBound.timeIntervalSince(data.window.lowerBound) / 86_400
        return days > 1.5
            ? time.formatted(.dateTime.weekday(.abbreviated).day())
            : time.formatted(date: .omitted, time: .shortened)
    }
}

private struct TimelineLegend: View {
    let tiers: [String]
    let hasPressure: Bool

    var body: some View {
        HStack(spacing: 12) {
            item("CPU", TierStyle.total)
            ForEach(Array(tiers.enumerated()), id: \.offset) { i, name in item(name, TierStyle.color(i)) }
            if hasPressure { item("Memory pressure", TierStyle.memory, dash: [1, 3]) }
            item("Chip power", .orange)
            Spacer()
            Text("Click for a moment, drag for a range")
                .foregroundStyle(.tertiary)
        }
        .font(.caption)
    }

    private func item(_ name: String, _ color: Color, dash: [CGFloat] = []) -> some View {
        HStack(spacing: 4) {
            Path { path in
                path.move(to: CGPoint(x: 1, y: 1))
                path.addLine(to: CGPoint(x: 13, y: 1))
            }
            .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: dash.map { $0 * 1.4 }))
            .frame(width: 14, height: 2)
            Text(name).foregroundStyle(.secondary)
        }
    }
}

/// Above a graph: the selection, and the pointer. It is the only part that
/// changes while dragging.
private struct TimelineOverlay: View {
    let model: TimelineModel
    let proxy: ChartProxy
    let markers: [GraphMarker]
    let showsDay: Bool
    @State private var hovered: Date?

    /// How close, in points, a click must be to a mark to mean it.
    private static let reach: CGFloat = 6

    var body: some View {
        GeometryReader { geo in
            let plot = proxy.plotFrame.map { geo[$0] } ?? .zero
            ZStack(alignment: .topLeading) {
                selection(plot)
                MarkerHover(proxy: proxy, markers: markers, hovered: $hovered, showsDay: showsDay)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { drag in
                        guard abs(drag.translation.width) >= 4 else { return }
                        model.drag = part(drag, plot)
                    }
                    .onEnded { drag in
                        let part = abs(drag.translation.width) >= 4 ? part(drag, plot) : nil
                        model.drag = nil
                        if let part {
                            Task { await model.select(part) }
                        } else if let time = clicked(drag.location.x - plot.minX, plot) {
                            Task { await model.select(time) }
                        }
                    }
            )
        }
    }

    @ViewBuilder private func selection(_ plot: CGRect) -> some View {
        if let drag = model.drag {
            band(drag, plot)
        } else {
            switch model.selection {
            case .nothing: EmptyView()
            case let .range(part): band(part, plot)
            case let .moment(time):
                let shown = model.moment.map { Date(ms: $0.timeMs) } ?? time
                if let x = proxy.position(forX: shown), (0...plot.width).contains(x) {
                    Rectangle().fill(Color.accentColor)
                        .frame(width: 1.5, height: plot.height)
                        .offset(x: plot.minX + x - 0.75, y: plot.minY)
                }
            }
        }
    }

    @ViewBuilder private func band(_ part: ClosedRange<Date>, _ plot: CGRect) -> some View {
        if let a = proxy.position(forX: part.lowerBound), let b = proxy.position(forX: part.upperBound) {
            let (low, high) = (max(0, a), min(plot.width, b))
            if high > low {
                Rectangle().fill(Color.accentColor.opacity(0.18))
                    .overlay(Rectangle().strokeBorder(Color.accentColor.opacity(0.6)))
                    .frame(width: high - low, height: plot.height)
                    .offset(x: plot.minX + low, y: plot.minY)
            }
        }
    }

    private func time(_ x: CGFloat, _ plot: CGRect) -> Date? {
        proxy.value(atX: min(max(0, x), plot.width), as: Date.self)
    }

    private func part(_ drag: DragGesture.Value, _ plot: CGRect) -> ClosedRange<Date>? {
        guard let a = time(drag.startLocation.x - plot.minX, plot), let b = time(drag.location.x - plot.minX, plot)
        else { return nil }
        return min(a, b)...max(a, b)
    }

    /// A mark near the pointer wins: its time is a record's exact time.
    private func clicked(_ x: CGFloat, _ plot: CGRect) -> Date? {
        let near = markers
            .compactMap { m in proxy.position(forX: m.time).map { (m.time, abs($0 - x)) } }
            .filter { $0.1 <= Self.reach }
            .min { $0.1 < $1.1 }
        return near?.0 ?? time(x, plot)
    }
}

/// The view as chart points.
private struct TimelineData {
    struct Point: Identifiable {
        let id: Int
        let time: Date
        let value: Double
        /// Where the peak band starts.
        var low = 0.0
        /// Points only connect within their stretch between two gaps.
        let series: String
        /// The only point of its stretch, so a line wouldn't show it.
        var isAlone = false
    }

    let window: ClosedRange<Date>
    let gaps: [ClosedRange<Date>]
    let total: [Point]
    let peaks: [Point]
    let tiers: [[Point]]
    let pressure: [Point]
    let power: [Point]
    let powerPeaks: [Point]
    let maxWatts: Double

    init(_ view: HistoryView, _ range: TimelineRange) {
        window = range.from...range.to
        gaps = view.gaps.map { Date(ms: $0.fromMs)...Date(ms: $0.toMs) }
        let points = view.points
        var counts: [UInt32: Int] = [:]
        for p in points { counts[p.segment, default: 0] += 1 }

        func line(_ key: String, _ mean: (HistoryPoint) -> Mean?) -> [Point] {
            points.enumerated().compactMap { i, p in
                mean(p).map {
                    Point(id: i, time: Date(ms: p.timeMs), value: $0.avg, series: "\(key)-\(p.segment)",
                          isAlone: counts[p.segment] == 1)
                }
            }
        }
        func band(_ key: String, _ mean: (HistoryPoint) -> Mean?) -> [Point] {
            points.enumerated().compactMap { i, p in
                mean(p).map {
                    Point(id: i, time: Date(ms: p.timeMs), value: $0.max, low: $0.avg, series: "\(key)-\(p.segment)")
                }
            }
        }
        total = line("cpu") { $0.cpuPct }
        peaks = band("peak") { $0.cpuPct }
        tiers = view.tiers.indices.map { t in
            line("tier\(t)") { t < $0.tiers.count ? $0.tiers[t] : nil }
        }
        pressure = line("pressure") { $0.pressurePct }
        power = line("power") { $0.chipW }
        powerPeaks = band("watts") { $0.chipW }
        let peak = points.compactMap { $0.chipW?.max }.max() ?? 0
        // 10, 20, 50, 100 …: a scale that doesn't jump about while following.
        maxWatts = [5, 10, 20, 50, 100, 200, 500].first { $0 >= peak } ?? peak.rounded(.up)
    }
}
