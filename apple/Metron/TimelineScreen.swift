import AppKit
import Charts
import MetronKit
import SwiftUI
import UniformTypeIdentifiers

/// The Timeline window: the recorded history as a graph, and below it one
/// moment or the totals of a stretch.
struct TimelineScreen: View {
    let model: TimelineModel
    /// For the switch in an empty Timeline.
    var recorder: BackgroundRecorder?
    /// Where the pointer is at first, for the pictures.
    var pointer: CGFloat?
    @FocusState private var graphFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            TimelineBar(model: model)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            Divider()
            if let error = model.error { TimelineError(text: error) { model.dismissError() } }
            if model.isEmpty {
                NothingRecorded(recorder: recorder).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VSplitView {
                    VStack(spacing: 4) {
                        graphs
                        TimelineStrip(model: model)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .frame(minHeight: splits ? 275 : 232, idealHeight: splits ? 394 : 314, maxHeight: 600)
                    TimelineDetail(model: model)
                        .frame(maxWidth: .infinity, minHeight: 160, maxHeight: .infinity)
                }
            }
        }
        .task { await model.follow() }
    }

    /// Processes' CPU has a graph of its own: 100 % is one core there, and
    /// the whole Mac above it.
    private var splits: Bool { model.figure == .cpu && !model.drawn.isEmpty }

    @ViewBuilder private var graphs: some View {
        if let graph = model.graph {
            TimelineGraphs(
                model: model, graph: graph, range: model.shownRange,
                figure: model.figure, drawn: model.drawn, lines: model.lines, pointer: pointer
            )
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
                .help("Open a CSV file from the Record button or “metron record”")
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
    let recorder: BackgroundRecorder?

    var body: some View {
        RecordingOffer(
            status: recorder?.status, location: recorder?.location ?? .permanent,
            isBusy: recorder?.isBusy ?? false, failure: recorder?.failure
        ) { Task { await recorder?.turnOn() } }
        .task {
            while !Task.isCancelled {
                await recorder?.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }
}

/// An empty Timeline: turns the recorder on right here. When that isn't
/// enough, Settings says why.
struct RecordingOffer: View {
    let status: AgentStatus?
    var location = AppLocation.permanent
    var isBusy = false
    var failure: String?
    let turnOn: () -> Void
    @Environment(\.openSettings) private var openSettings
    @AppStorage(SettingsTab.key) private var tab = SettingsTab.general

    var body: some View {
        ContentUnavailableView {
            Label("Nothing recorded yet", systemImage: "clock.arrow.circlepath")
        } description: {
            if let failure {
                Text(failure)
            } else if status?.state == .recording {
                Text("Recording is on. The first records appear here in a few seconds.")
            } else {
                Text("Turn on background recording and Metron keeps the last 7 days, up to 500 MB, also while it is closed. Everything stays on this Mac.")
            }
        } actions: {
            if isBusy {
                ProgressView().controlSize(.small)
            } else if status?.installed == false, status?.state != .recording, location == .permanent {
                Button("Turn On Background Recording", action: turnOn).buttonStyle(.borderedProminent)
            }
            Button("Recording Settings…") {
                tab = .recording
                openSettings()
            }
        }
    }
}

// MARK: Graphs

/// The load graph, the processes' lines and the power graph under them, on
/// the same time axis.
private struct TimelineGraphs: View {
    let model: TimelineModel
    let graph: HistoryView
    let range: TimelineRange
    let figure: Figure
    let drawn: DrawnNames
    /// Until the ones for `figure` are read, those of another.
    let lines: TimelineModel.Lines
    let pointer: CGFloat?

    var body: some View {
        let data = TimelineData(graph, range, figure: figure)
        let lines = lines.figure == figure ? lines.all : []
        let marks = GraphMarkers(
            window: range.from...range.to, events: graph.events, recordings: [],
            groupedBy: range.length / 300
        )
        VStack(alignment: .leading, spacing: 4) {
            TimelineLegend(
                figure: figure, tiers: graph.tiers, hasPressure: !data.pressure.isEmpty, hasPower: !data.power.isEmpty
            ) { figure in Task { await model.show(figure) } }
            if figure == .cpu {
                LoadChart(data: data, isLast: data.power.isEmpty && drawn.isEmpty, markers: marks.markers) { proxy in
                    TimelineOverlay(model: model, proxy: proxy, markers: marks.markers, showsDay: range.length > 86_400)
                }
            }
            if !drawn.isEmpty {
                DrawnLegend(drawn: drawn, lines: lines, figure: figure) { name in Task { await model.toggle(name) } }
            }
            if figure != .cpu || !drawn.isEmpty {
                let curves = LineData(lines, drawn: drawn, figure: figure, mac: data.mac)
                LinesChart(data: data, curves: curves, showsTimes: data.power.isEmpty) { proxy in
                    TimelineOverlay(
                        model: model, proxy: proxy, markers: [], showsDay: range.length > 86_400, curves: curves,
                        pointer: pointer
                    )
                }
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
    /// Nothing below it has the times.
    let isLast: Bool
    let markers: [GraphMarker]
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    var body: some View {
        Chart {
            GapMarks(gaps: data.gaps)
            // From the average up to the peak: short spikes stay visible
            // however much time one point covers.
            PeakBand(points: data.peaks, color: TierStyle.total.opacity(0.14))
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
        .modifier(TimelineAxes(data: data, values: [50, 100], showsTimes: isLast) { "\(Int($0))%" })
        .chartOverlay { overlay($0) }
        .accessibilityLabel("Recorded CPU, tier load and memory pressure")
    }
}

/// Processes, and for GPU and network the whole Mac, which is measured in
/// the same unit.
private struct LinesChart<Overlay: View>: View {
    let data: TimelineData
    let curves: LineData
    let showsTimes: Bool
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    var body: some View {
        Chart {
            GapMarks(gaps: data.gaps)
            // One line has room for its peaks, several would hide each other.
            PeakBand(points: curves.peaks, color: curves.peakColor.opacity(0.2))
            LineMarks(points: curves.mac, color: TierStyle.total, style: StrokeStyle(lineWidth: 1.5))
            ForEach(curves.lines, id: \.name) { line in
                LineMarks(points: line.points, color: line.color, style: StrokeStyle(lineWidth: 2, lineJoin: .round))
            }
        }
        .chartYScale(domain: 0...curves.top)
        .modifier(TimelineAxes(
            data: data, values: [curves.top / 2, curves.top], showsTimes: showsTimes, label: curves.axisLabel
        ))
        .chartOverlay { overlay($0) }
        .overlay {
            if curves.isEmpty {
                Text("No \(curves.figure.title) figures in this time").font(.callout).foregroundStyle(.secondary)
            }
        }
        .accessibilityLabel("Recorded \(curves.figure.title) of \(curves.spoken)")
    }
}

private struct PowerChart<Overlay: View>: View {
    let data: TimelineData
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    var body: some View {
        Chart {
            GapMarks(gaps: data.gaps)
            PeakBand(points: data.powerPeaks, color: .orange.opacity(0.18))
            LineMarks(points: data.power, color: .orange, style: StrokeStyle(lineWidth: 1.5))
        }
        .chartYScale(domain: 0...data.maxWatts)
        .modifier(TimelineAxes(data: data, values: [data.maxWatts], showsTimes: true) { "\(Int($0)) W" })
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

/// From the average up to the peak.
private struct PeakBand: ChartContent {
    let points: [TimelineData.Point]
    let color: Color

    var body: some ChartContent {
        AreaPlot(
            points, x: .value("Time", \.time), yStart: .value("Average", \.low), yEnd: .value("Peak", \.value),
            series: .value("Series", \.series)
        )
        .foregroundStyle(color)
    }
}

private struct LineMarks: ChartContent {
    let points: [TimelineData.Point]
    let color: Color
    let style: StrokeStyle

    var body: some ChartContent {
        // One plot for the whole line: a mark per point costs far more.
        LinePlot(
            points, x: .value("Time", \.time), y: .value("Value", \.value), series: .value("Series", \.series)
        )
        .foregroundStyle(color)
        .lineStyle(style)
        ForEach(points.filter(\.isAlone)) { p in
            PointMark(x: .value("Time", p.time), y: .value("Value", p.value))
                .foregroundStyle(color)
                .symbolSize(8)
        }
    }
}

/// All graphs share these, and the labels have a fixed width: that keeps
/// their plots exactly on top of each other.
private struct TimelineAxes: ViewModifier {
    let data: TimelineData
    let values: [Double]
    let showsTimes: Bool
    let label: (Double) -> String

    func body(content: Content) -> some View {
        content
            .chartXScale(domain: data.window)
            .chartXAxis {
                AxisMarks(values: .automatic(desiredCount: 8)) { value in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3]))
                    if showsTimes, let time = value.as(Date.self) {
                        AxisValueLabel { Text(clock(time)).font(.caption2) }
                    }
                }
            }
            .chartYAxis {
                AxisMarks(position: .trailing, values: values) { value in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                    AxisValueLabel {
                        if let v = value.as(Double.self) {
                            Text(label(v)).font(.caption2).lineLimit(1).frame(width: 40, alignment: .leading)
                        }
                    }
                }
            }
            .chartLegend(.hidden)
            .transaction { $0.animation = nil }
    }

    private func clock(_ time: Date) -> String {
        let days = data.window.upperBound.timeIntervalSince(data.window.lowerBound) / 86_400
        return days > 1.5
            ? time.formatted(.dateTime.weekday(.abbreviated).day())
            : time.formatted(date: .omitted, time: .shortened)
    }
}

private struct TimelineLegend: View {
    let figure: Figure
    let tiers: [String]
    let hasPressure: Bool
    let hasPower: Bool
    let show: (Figure) -> Void

    var body: some View {
        HStack(spacing: 12) {
            Picker("Figure", selection: Binding(get: { figure }, set: { show($0) })) {
                ForEach(Figure.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)
            .fixedSize()
            .help("What the graph shows, of the whole Mac and of the processes you pick below")
            if figure == .cpu {
                item("CPU", TierStyle.total)
                ForEach(Array(tiers.enumerated()), id: \.offset) { i, name in item(name, TierStyle.color(i)) }
                if hasPressure { item("Memory pressure", TierStyle.memory, dash: [1, 3]) }
            } else {
                item("This Mac", TierStyle.total)
            }
            if hasPower { item("Chip power", .orange) }
            ViewThatFits(in: .horizontal) {
                Text("Click for a moment, drag for a range, ⌘-scroll to zoom").fixedSize()
                Text("⌘-scroll to zoom").fixedSize()
                Color.clear.frame(width: 0, height: 0)
            }
            .foregroundStyle(.tertiary)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .font(.caption)
        .lineLimit(1)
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

/// The names drawn as lines. A click on one takes it away.
private struct DrawnLegend: View {
    let drawn: DrawnNames
    let lines: [ProcessLine]
    let figure: Figure
    let remove: (String) -> Void

    var body: some View {
        HStack(spacing: 12) {
            ForEach(drawn.entries, id: \.name) { entry in
                let isUnknown = lines.first { $0.name == entry.name }?.points.isEmpty == true
                Button { remove(entry.name) } label: {
                    HStack(spacing: 4) {
                        Capsule().fill(LineStyle.color(entry.slot)).frame(width: 14, height: 2)
                        Text(isUnknown ? "\(entry.name) (none)" : entry.name)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Image(systemName: "xmark").imageScale(.small).foregroundStyle(.tertiary)
                    }
                    .foregroundStyle(.secondary)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help(isUnknown
                    ? "It used none in this time, or macOS doesn't say how much. Click to take it away."
                    : "Click to take “\(entry.name)” out of the graph")
                .accessibilityLabel("Take \(entry.name) out of the graph")
            }
            Spacer(minLength: 0)
            Text(note).foregroundStyle(.tertiary).fixedSize()
                .help("Up to 3 hours, a line is drawn from records that list the ten busiest processes. "
                    + "A gap means the process wasn't among them, so nobody knows what it used.")
        }
        .font(.caption)
        .padding(.top, 2)
    }

    private var note: String {
        switch figure {
        case .cpu: "100% is one core"
        case .gpu: "Share of the GPU's time"
        case .network: "Per second, received and sent together"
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
    /// What the pointer reads out.
    var curves: LineData?
    @State private var hovered: Date?
    /// Points from the plot's left edge.
    @State var pointer: CGFloat?

    /// How close, in points, a click must be to a mark to mean it.
    private static let reach: CGFloat = 6

    var body: some View {
        GeometryReader { geo in
            let plot = proxy.plotFrame.map { geo[$0] } ?? .zero
            ZStack(alignment: .topLeading) {
                selection(plot)
                if let curves {
                    CurveHover(proxy: proxy, plot: plot, curves: curves, showsDay: showsDay, pointer: $pointer)
                } else {
                    MarkerHover(proxy: proxy, markers: markers, hovered: $hovered, showsDay: showsDay)
                }
            }
            .background(ZoomCatcher { factor, x in
                guard plot.width > 0 else { return }
                let share = (x - plot.minX) / plot.width
                Task { await model.zoom(by: factor, at: share) }
            })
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
                        } else if let mark = clickedMark(drag.location.x - plot.minX) {
                            Task { await model.select(mark) }
                        } else if let time = time(drag.location.x - plot.minX, plot) {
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
    private func clickedMark(_ x: CGFloat) -> GraphMarker? {
        markers
            .compactMap { m in proxy.position(forX: m.time).map { (m, abs($0 - x)) } }
            .filter { $0.1 <= Self.reach }
            .min { $0.1 < $1.1 }?.0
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
    /// The whole Mac's line for GPU or network.
    let mac: [Point]

    init(_ view: HistoryView, _ range: TimelineRange, figure: Figure) {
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
        mac = switch figure {
        case .cpu: []
        case .gpu: line("mac") { $0.gpuPct }
        case .network: line("mac") { $0.traffic }
        }
        let peak = points.compactMap { $0.chipW?.max }.max() ?? 0
        // 10, 20, 50, 100 …: a scale that doesn't jump about while following.
        maxWatts = [5, 10, 20, 50, 100, 200, 500].first { $0 >= peak } ?? peak.rounded(.up)
    }
}

/// The processes' lines as chart points.
private struct LineData {
    struct Line {
        let name: String
        let color: Color
        let points: [TimelineData.Point]
    }

    let figure: Figure
    let lines: [Line]
    let mac: [TimelineData.Point]
    /// Average to peak, when there is only one line.
    let peaks: [TimelineData.Point]
    let peakColor: Color
    let top: Double

    init(_ lines: [ProcessLine], drawn: DrawnNames, figure: Figure, mac: [TimelineData.Point]) {
        self.figure = figure
        self.mac = mac
        self.lines = lines.compactMap { line in
            guard let slot = drawn.slot(line.name) else { return nil }
            var counts: [UInt32: Int] = [:]
            for p in line.points { counts[p.segment, default: 0] += 1 }
            let points = line.points.enumerated().map { i, p in
                TimelineData.Point(
                    id: i, time: Date(ms: p.timeMs), value: p.value.avg, series: "\(slot)-\(p.segment)",
                    isAlone: counts[p.segment] == 1
                )
            }
            return Line(name: line.name, color: LineStyle.color(slot), points: points)
        }
        peaks = mac.isEmpty && lines.count == 1
            ? lines[0].points.enumerated().map { i, p in
                TimelineData.Point(
                    id: i, time: Date(ms: p.timeMs), value: p.value.max, low: p.value.avg, series: "peak-\(p.segment)"
                )
            }
            : []
        peakColor = self.lines.first?.color ?? .clear
        let all = [mac, peaks] + self.lines.map(\.points)
        top = figure.top(peak: all.lazy.flatMap { $0 }.map(\.value).max() ?? 0)
    }

    var isEmpty: Bool { mac.isEmpty && lines.allSatisfy(\.points.isEmpty) }
    var spoken: String { ((mac.isEmpty ? [] : ["this Mac"]) + lines.map(\.name)).joined(separator: ", ") }

    /// Without "/s", which has no room there.
    func axisLabel(_ value: Double) -> String {
        figure == .network ? String(figure.text(value).dropLast(2)) : "\(Int(value))%"
    }

    /// Every line's figure at `time`, largest first; none where it has a gap
    /// of more than `reach` seconds.
    func figures(at time: Date, reach: TimeInterval) -> [(name: String, color: Color, value: Double)] {
        func value(_ points: [TimelineData.Point]) -> Double? {
            var (low, high) = (0, points.count)
            while low < high {
                let middle = (low + high) / 2
                if points[middle].time < time { low = middle + 1 } else { high = middle }
            }
            let near = [low - 1, low].filter(points.indices.contains).map { points[$0] }
                .min { abs($0.time.timeIntervalSince(time)) < abs($1.time.timeIntervalSince(time)) }
            return near.flatMap { abs($0.time.timeIntervalSince(time)) <= reach ? $0.value : nil }
        }
        let own = lines.compactMap { line in value(line.points).map { (line.name, line.color, $0) } }
        return (value(mac).map { [("This Mac", TierStyle.total, $0)] } ?? []) + own.sorted { $0.2 > $1.2 }
    }
}

/// The lines' figures under the pointer.
private struct CurveHover: View {
    let proxy: ChartProxy
    let plot: CGRect
    let curves: LineData
    let showsDay: Bool
    @Binding var pointer: CGFloat?

    private static let width: CGFloat = 220

    var body: some View {
        ZStack(alignment: .topLeading) {
            Rectangle()
                .fill(.clear)
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let point):
                        let x = point.x - plot.minX
                        pointer = x >= 0 && x <= plot.width ? x : nil
                    case .ended:
                        pointer = nil
                    }
                }
            if let pointer, let time = proxy.value(atX: pointer, as: Date.self),
               let next = proxy.value(atX: pointer + 6, as: Date.self)
            {
                let figures = curves.figures(at: time, reach: max(next.timeIntervalSince(time), 10))
                if !figures.isEmpty {
                    let left = plot.minX + pointer
                    Rectangle().fill(.secondary)
                        .frame(width: 1, height: plot.height)
                        .offset(x: left, y: plot.minY)
                    bubble(time, figures)
                        .frame(width: Self.width)
                        .fixedSize()
                        .offset(x: left + 8 + Self.width > plot.maxX ? max(0, left - 8 - Self.width) : left + 8, y: plot.minY + 2)
                }
            }
        }
        .allowsHitTesting(true)
    }

    private func bubble(_ time: Date, _ figures: [(name: String, color: Color, value: Double)]) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(time.formatted(date: showsDay ? .abbreviated : .omitted, time: .shortened)).foregroundStyle(.secondary)
            ForEach(figures, id: \.name) { figure in
                HStack(spacing: 5) {
                    Capsule().fill(figure.color).frame(width: 10, height: 2)
                    Text(figure.name).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    Text(curves.figure.text(figure.value))
                }
            }
        }
        .font(.caption)
        .monospacedDigit()
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .background(.regularMaterial, in: .rect(cornerRadius: 6))
        .allowsHitTesting(false)
    }
}

/// Pinching and ⌘-scrolling over a graph. SwiftUI has no scroll events, and
/// a view on top that took them would take the clicks as well, so this
/// watches the events on their way to the window.
struct ZoomCatcher: NSViewRepresentable {
    /// How many times as much time to show, and where the pointer is.
    let zoom: @MainActor (_ factor: Double, _ x: CGFloat) -> Void

    func makeNSView(context: Context) -> CatcherView { CatcherView() }
    func updateNSView(_ view: CatcherView, context: Context) { view.zoom = zoom }

    /// Nil for an event that isn't about zooming.
    nonisolated static func factor(
        _ type: NSEvent.EventType, magnification: CGFloat = 0, deltaY: CGFloat = 0, isPrecise: Bool = true,
        command: Bool = false
    ) -> Double? {
        switch type {
        case .magnify:
            return exp(-magnification)
        case .scrollWheel where command:
            // A wheel counts notches, a trackpad points.
            return exp(-deltaY * (isPrecise ? 0.006 : 0.12))
        default:
            return nil
        }
    }

    final class CatcherView: NSView {
        var zoom: @MainActor (Double, CGFloat) -> Void = { _, _ in }
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stop()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { [weak self] event in
                MainActor.assumeIsolated { self?.take(event) == true } ? nil : event
            }
        }

        isolated deinit { stop() }

        private func stop() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }

        /// Whether the event was meant for this graph.
        private func take(_ event: NSEvent) -> Bool {
            guard event.window === window else { return false }
            let place = convert(event.locationInWindow, from: nil)
            guard bounds.contains(place) else { return false }
            let isScroll = event.type == .scrollWheel
            guard let factor = ZoomCatcher.factor(
                event.type, magnification: isScroll ? 0 : event.magnification,
                deltaY: isScroll ? event.scrollingDeltaY : 0,
                isPrecise: isScroll && event.hasPreciseScrollingDeltas, command: event.modifierFlags.contains(.command)
            ) else { return false }
            if factor != 1 { zoom(factor, place.x) }
            return true
        }
    }
}
