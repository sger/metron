import MetronKit
import SwiftUI

/// What a click on a tile opens: its figures in words, the last five minutes
/// and the five processes behind it.
struct TileDetails: View {
    let tile: Tile
    let snapshot: Snapshot
    let history: SystemHistory
    let select: (Int32) -> Void

    private static let width: CGFloat = 250

    var body: some View {
        let summary = TileSummary(tile, snapshot)
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(TileSummary.title(tile, snapshot)).font(.headline)
                Spacer()
                Text(summary.value).font(.headline).monospacedDigit()
            }
            ForEach(summary.sentences, id: \.text) { sentence in
                Text(sentence.text)
                    .font(.callout)
                    .foregroundStyle(sentence.isWarning ? .red : .primary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            graph
            if !summary.figures.isEmpty {
                Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 3) {
                    ForEach(summary.figures, id: \.name) { figure in
                        GridRow {
                            Text(figure.name).foregroundStyle(.secondary)
                            Text(figure.value).monospacedDigit()
                        }
                    }
                }
                .font(.callout)
            }
            Divider()
            processes(summary)
            if let note = summary.note {
                Text(note)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(width: Self.width, alignment: .leading)
        .padding(14)
    }

    private var graph: some View {
        let lines = TrendGraph.Line.of(tile, in: snapshot)
        let peak = history.points.lazy.flatMap { p in lines.compactMap { $0.value(p) } }.max()
        return VStack(alignment: .leading, spacing: 2) {
            TrendGraph(history: history, lines: lines, least: TrendGraph.least(tile))
                .frame(height: 64)
                .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 4))
            HStack(spacing: 8) {
                ForEach(lines.filter { $0.name != nil }, id: \.name) { line in
                    HStack(spacing: 3) {
                        Circle().fill(line.color).frame(width: 6, height: 6)
                        Text(line.name ?? "")
                    }
                }
                Spacer()
                if let peak { Text("5 minutes · peak \(TrendGraph.text(tile, peak))").monospacedDigit() }
            }
            .font(.caption2)
            .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private func processes(_ summary: TileSummary) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(summary.listTitle).font(.subheadline.weight(.semibold))
            let top = topProcesses(snapshot.processes, limit: 5) { tile.share(of: $0, in: snapshot) }
            if let waiting = summary.waiting {
                Text(waiting).font(.callout).foregroundStyle(.secondary)
            } else if top.isEmpty {
                Text("None right now").font(.callout).foregroundStyle(.secondary)
            }
            ForEach(top, id: \.row.pid) { entry in
                Button {
                    select(entry.row.pid)
                } label: {
                    HStack(spacing: 6) {
                        Image(nsImage: ProcessIcons.icon(forPath: entry.row.path)).resizable().frame(width: 14, height: 14)
                        Text(entry.row.name).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 8)
                        Text(tile.text(entry.value)).monospacedDigit().foregroundStyle(.secondary)
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help("Select it in the list")
            }
            .font(.callout)
        }
    }
}

/// A tile's figures in words, for its details and for VoiceOver.
struct TileSummary {
    struct Sentence {
        var text: String
        var isWarning = false
    }

    var value = ""
    var sentences: [Sentence] = []
    var figures: [(name: String, value: String)] = []
    var listTitle = "Busiest processes"
    /// Why there is no list yet, or never.
    var waiting: String?
    var note: String?

    static func title(_ tile: Tile, _ s: Snapshot) -> String {
        switch tile {
        case .cluster(let id):
            guard let cluster = s.clusters.first(where: { $0.clusterId == id }),
                  let tier = s.tiers.first(where: { $0.index == cluster.tier }) else { return "Cores" }
            return tier.clusterIds.count > 1 ? "\(tier.name) \(id)" : tier.name
        case .gpu: return "GPU"
        case .memory: return "Memory"
        case .network: return "Network"
        case .disk: return "Disk"
        case .battery: return "Battery"
        case .power: return "Power"
        }
    }

    /// Everything the tile shows, read aloud.
    static func spoken(_ tile: Tile, _ s: Snapshot) -> String {
        let summary = Self(tile, s)
        return ([summary.value] + summary.sentences.map(\.text) + summary.figures.map { "\($0.name) \($0.value)" })
            .filter { !$0.isEmpty }.joined(separator: ", ")
    }

    init(_ tile: Tile, _ s: Snapshot) {
        switch tile {
        case .cluster(let id): cores(id, s)
        case .gpu: gpu(s)
        case .memory: memory(s)
        case .network: network(s)
        case .disk: disk(s)
        case .battery: battery(s)
        case .power: power(s)
        }
    }

    private mutating func add(_ name: String, _ value: String?) {
        if let value { figures.append((name, value)) }
    }

    private mutating func cores(_ id: UInt32, _ s: Snapshot) {
        guard let cluster = s.clusters.first(where: { $0.clusterId == id }),
              let tier = s.tiers.first(where: { $0.index == cluster.tier }) else { return }
        value = Format.percent(cluster.loadPct)
        if cluster.activePct != nil {
            add("Frequency", Format.mhz(cluster.freqMhz) + (tier.maxFreqMhz.map { " of \($0)" } ?? ""))
        }
        add("Capacity used", cluster.capacityPct.map(Format.percent))
        add("Cores", String(cluster.logicalIds.count))
        guard s.tiers.count == 2 else { return }
        listTitle = "Busiest on \(tier.name)"
        note = tier.clusterIds.count > 1
            ? "The graph and the processes are for all \(tier.coreCount) \(tier.name) cores: macOS doesn't say which cluster a process ran on."
            : nil
    }

    private mutating func gpu(_ s: Snapshot) {
        value = s.gpu.map { Format.percent($0.activePct) } ?? ProcessFormat.missing
        if let gpu = s.gpu { add("Frequency", Format.mhz(gpu.freqMhz)) }
        add("Power", s.power.map { Format.watts($0.gpuW) })
        add("Temperature", s.temps?.gpuC.map(Self.degrees))
        waiting = Self.waiting(for: s.processGpu)
    }

    private mutating func memory(_ s: Snapshot) {
        listTitle = "Largest processes"
        note = "Memory that processes share counts for each of them."
        guard let m = s.memory else { return value = ProcessFormat.missing }
        value = Format.gigabytes(m.ramUsed)
        add("Pressure", m.pressurePct.map { "\($0)%" })
        add("RAM", "\(Format.gigabytes(m.ramUsed)) of \(Format.gigabytes(m.ramTotal))")
        add("Swap", "\(Format.gigabytes(m.swapUsed)) of \(Format.gigabytes(m.swapTotal))")
    }

    private mutating func network(_ s: Snapshot) {
        waiting = Self.waiting(for: s.processNetwork)
        note = "Wi-Fi and Ethernet, without traffic within this Mac. "
            + "macOS shows network use only for your own processes, so they don't add up to the total."
        guard let n = s.network else { return value = ProcessFormat.missing }
        value = ProcessFormat.rate(n.inPerS + n.outPerS)
        add("Received", ProcessFormat.bytesPerSecond(n.inPerS))
        add("Sent", ProcessFormat.bytesPerSecond(n.outPerS))
        let vpn = n.vpnInPerS + n.vpnOutPerS
        if vpn >= 1 { add("Of it by VPN", ProcessFormat.bytesPerSecond(vpn)) }
    }

    private mutating func disk(_ s: Snapshot) {
        guard let d = s.disk else { return value = ProcessFormat.missing }
        value = ProcessFormat.rate(d.readPerS + d.writtenPerS)
        for drive in d.drives {
            // One drive needs no name.
            let name = d.drives.count > 1 ? drive.name + ": " : ""
            sentences.append(Sentence(text: name + drive.summary, isWarning: drive.health?.warning == true))
        }
        add("Read", ProcessFormat.bytesPerSecond(d.readPerS))
        add("Written", ProcessFormat.bytesPerSecond(d.writtenPerS))
        if let h = d.drives.first?.health {
            add("Temperature", h.tempC.map(Self.degrees))
            add("Spare blocks", "\(h.sparePct)%")
            add("Media errors", String(h.mediaErrors))
        }
    }

    private mutating func battery(_ s: Snapshot) {
        guard let b = s.battery else { return value = ProcessFormat.missing }
        listTitle = "Most energy"
        value = Format.percent(b.chargePct)
        let text = ([b.summary] + [b.timeLeft].compactMap(\.self)).joined(separator: " · ")
        sentences.append(Sentence(text: text, isWarning: b.isLow))
        if b.state != .idle { add(b.state == .charging ? "Charging with" : "Using", b.watts) }
        add("Maximum capacity", b.maxCapacityPct.map(Format.percent))
        add("Cycles", b.cycles.map { String($0) })
        add("Temperature", b.tempC.map(Self.degrees))
        note = "Processes use CPU energy only; the display and radios come on top."
    }

    private mutating func power(_ s: Snapshot) {
        listTitle = "Most energy"
        guard let p = s.power else {
            value = ProcessFormat.missing
            if let why = s.powerUnavailableReason { sentences.append(Sentence(text: why)) }
            return
        }
        value = Format.watts(p.chipW)
        add("CPU", ProcessFormat.cpuWatts(p))
        add("GPU", Format.watts(p.gpuW))
        add("Neural Engine", Format.watts(p.aneW))
        add("Memory", Format.watts(p.ramW))
        add("Whole system", p.systemW.map(Format.watts))
        add("CPU temperature", s.temps?.cpuC.map(Self.degrees))
        for fan in s.fans { add(fan.name, "\(fan.rpm)" + (fan.maxRpm.map { " of \($0)" } ?? "") + " rpm") }
        note = ProcessFormat.cpuPowerNote(p)
    }

    /// GPU and network are only read since the details opened.
    private static func waiting(for reading: UsageReading?) -> String? {
        if case .unavailable(let reason) = reading?.status { return "Unavailable: \(reason)" }
        return reading?.intervalMs == nil ? "Reading…" : nil
    }

    private static func degrees(_ c: Double) -> String { String(format: "%.0f °C", c) }
}

/// The last five minutes of one or two figures. Plain paths, because Swift
/// Charts was the largest part of the app's main-thread time.
struct TrendGraph: View {
    struct Line {
        var name: String?
        let color: Color
        let value: (SystemPoint) -> Double?

        /// A tile's lines. The snapshot is only needed for its clusters.
        static func of(_ tile: Tile, in snapshot: Snapshot? = nil) -> [Line] {
            switch tile {
            case .cluster(let id):
                let tier = Int(snapshot?.clusters.first { $0.clusterId == id }?.tier ?? 0)
                return [Line(color: TierStyle.color(tier)) { tier < $0.tierLoadPct.count ? $0.tierLoadPct[tier] : nil }]
            case .gpu: return [Line(color: TierStyle.gpu, value: \.gpuPct)]
            case .memory: return [Line(name: "Pressure", color: TierStyle.memory, value: \.memoryPressurePct)]
            case .network:
                return [
                    Line(name: "Received", color: TierStyle.received, value: \.netInPerS),
                    Line(name: "Sent", color: TierStyle.sent, value: \.netOutPerS),
                ]
            case .disk:
                return [
                    Line(name: "Read", color: TierStyle.read, value: \.diskReadPerS),
                    Line(name: "Written", color: TierStyle.written, value: \.diskWrittenPerS),
                ]
            case .battery: return [Line(color: TierStyle.battery, value: \.batteryPct)]
            case .power: return [Line(color: .orange, value: \.chipW)]
            }
        }
    }

    /// What fills the graph at least, so that next to nothing looks like it.
    static func least(_ tile: Tile) -> Double {
        switch tile {
        case .cluster, .gpu, .memory, .battery: 100
        case .network: 100 * 1024
        case .disk: 1024 * 1024
        case .power: 5
        }
    }

    static func text(_ tile: Tile, _ value: Double) -> String {
        switch tile {
        case .cluster, .gpu, .memory, .battery: Format.percent(value)
        case .network, .disk: ProcessFormat.rate(value)
        case .power: Format.watts(value)
        }
    }

    let history: SystemHistory
    let lines: [Line]
    let least: Double

    var body: some View {
        // At most 250 pt wide: wider ones that redraw every tick leak on
        // macOS 27.
        Canvas { context, size in
            guard let end = history.points.last?.time else { return }
            let series = lines.map { line in
                (line.color, history.points.compactMap { p in line.value(p).map { (time: p.time, value: $0) } })
            }
            let peak = series.lazy.flatMap(\.1).map(\.value).max() ?? 0
            let top = least == 100 ? 100 : SparklineShape.top(peak: peak, least: least)
            for (color, values) in series {
                let points = SparklineShape.points(
                    values, end: end, window: Double(SystemHistory.capacity), top: top, size: size
                ).map { CGPoint(x: $0.x, y: size.height - $0.y) } // y grows downwards here
                guard let first = points.first, let last = points.last else { continue }
                var line = Path()
                line.addLines(points)
                if lines.count == 1 {
                    var area = line
                    area.addLine(to: CGPoint(x: last.x, y: size.height))
                    area.addLine(to: CGPoint(x: first.x, y: size.height))
                    area.closeSubpath()
                    context.fill(area, with: .color(color.opacity(0.18)))
                }
                context.stroke(line, with: .color(color), lineWidth: 1.2)
            }
        }
        .accessibilityHidden(true)
    }
}
