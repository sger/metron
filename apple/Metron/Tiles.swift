import MetronKit
import SwiftUI

/// The compact tiles to the right of the graph: one per cluster (fastest
/// tier first), then GPU, memory, network above disk, battery and power. A
/// click opens a tile's details.
struct TilesRow: View {
    let snapshot: Snapshot
    let history: SystemHistory
    var hidden: Set<TileKind> = []
    /// The tile whose details are open.
    var open: Binding<Tile?> = .constant(nil)
    /// A process was clicked in the details.
    var select: (Int32) -> Void = { _ in }

    private static let spacing: CGFloat = 8

    /// How wide the row is: every tile has a fixed width.
    static func width(for snapshot: Snapshot, hidden: Set<TileKind> = []) -> CGFloat {
        let shown = Shown(snapshot, hidden: hidden)
        var widths = shown.clusters.map { ClusterTile.width(cores: snapshot.cores(inCluster: $0.cluster).count) }
        if shown.has(.gpu) { widths.append(GpuTile.width) }
        if shown.has(.memory) { widths.append(MemoryTile.width) }
        if shown.has(.network) || shown.has(.disk) { widths.append(TrafficTile.width) }
        if shown.has(.battery) { widths.append(BatteryTile.width) }
        if shown.has(.power) { widths.append(PowerTile.width) }
        return widths.reduce(0) { $0 + $1 + 2 * TileBackground.padding } + CGFloat(max(widths.count - 1, 0)) * spacing
    }

    /// The tiles there is something to show for and the user wants.
    private struct Shown {
        struct Cluster {
            var tier: TierInfo
            var cluster: ClusterSample
            /// Show the cluster's number: the tier has more than one.
            var isNumbered: Bool
        }
        var clusters: [Cluster] = []
        private var kinds: Set<TileKind>

        init(_ s: Snapshot, hidden: Set<TileKind>) {
            kinds = Set(TileKind.allCases).subtracting(hidden)
            if s.battery == nil { kinds.remove(.battery) }
            guard kinds.contains(.cores) else { return }
            clusters = s.tiers.flatMap { tier in
                let clusters = s.clusters(inTier: tier)
                return clusters.map { Cluster(tier: tier, cluster: $0, isNumbered: clusters.count > 1) }
            }
        }

        func has(_ kind: TileKind) -> Bool { kinds.contains(kind) }
    }

    var body: some View {
        let shown = Shown(snapshot, hidden: hidden)
        HStack(spacing: Self.spacing) {
            ForEach(shown.clusters, id: \.cluster.clusterId) { c in
                tile(.cluster(c.cluster.clusterId)) {
                    ClusterTile(snapshot: snapshot, tier: c.tier, cluster: c.cluster, numbered: c.isNumbered)
                }
            }
            if shown.has(.gpu) { tile(.gpu) { GpuTile(snapshot: snapshot) } }
            if shown.has(.memory) { tile(.memory) { MemoryTile(memory: snapshot.memory) } }
            if shown.has(.network) || shown.has(.disk) {
                VStack(spacing: Self.spacing) {
                    if shown.has(.network) { tile(.network) { TrafficTile.network(snapshot, history) } }
                    if shown.has(.disk) { tile(.disk) { TrafficTile.disk(snapshot, history) } }
                }
            }
            if shown.has(.battery), let battery = snapshot.battery {
                tile(.battery) { BatteryTile(battery: battery) }
            }
            if shown.has(.power) { tile(.power) { PowerTile(snapshot: snapshot, history: history) } }
        }
    }

    /// A tile that opens its details. VoiceOver reads its figures, not its
    /// bars.
    private func tile(_ tile: Tile, @ViewBuilder _ content: () -> some View) -> some View {
        Button {
            open.wrappedValue = open.wrappedValue == tile ? nil : tile
        } label: {
            content().contentShape(.rect(cornerRadius: 8))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(TileSummary.title(tile, snapshot))
        .accessibilityValue(TileSummary.spoken(tile, snapshot))
        .accessibilityHint("Shows the last five minutes and the busiest processes")
        .popover(
            isPresented: Binding(
                get: { open.wrappedValue == tile },
                set: { if !$0, open.wrappedValue == tile { open.wrappedValue = nil } }
            ),
            arrowEdge: .bottom
        ) {
            TileDetails(tile: tile, snapshot: snapshot, history: history, select: select)
        }
    }
}

/// Tile header: a coloured dot, a title and a detail line.
private struct TileHeader: View {
    let color: Color
    let title: String
    var detail: String?
    /// A second detail line.
    var note: String?
    /// Turns the dot into a sign of the same size, so nothing moves.
    var warns = false

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Circle().fill(warns ? .clear : color).frame(width: 7, height: 7)
                    .overlay {
                        if warns {
                            Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 9)).foregroundStyle(.red)
                        }
                    }
                Text(title).font(.caption.weight(.semibold)).lineLimit(1)
            }
            if let detail {
                Text(detail)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                    .lineLimit(1)
            }
            if let note {
                Text(note)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                    .lineLimit(1)
            }
        }
    }
}

private struct ClusterTile: View {
    let snapshot: Snapshot
    let tier: TierInfo
    let cluster: ClusterSample
    let numbered: Bool

    private static let barWidth: CGFloat = 16
    private static let gap: CGFloat = 4

    static func width(cores: Int) -> CGFloat {
        max(CGFloat(cores) * barWidth + CGFloat(max(cores - 1, 0)) * gap, 96)
    }

    var body: some View {
        let cores = snapshot.cores(inCluster: cluster)
        let color = TierStyle.color(tier.index)
        VStack(alignment: .leading, spacing: 6) {
            TileHeader(
                color: color,
                title: numbered ? "\(tier.name) \(cluster.clusterId)" : tier.name,
                // Without IOReport the clock is unknown, which isn't "idle".
                detail: Format.percent(cluster.loadPct)
                    + (cluster.activePct == nil ? "" : " · \(Format.clock(cluster.freqMhz, active: nil))"),
                note: cluster.capacityPct.map { "\(Format.percent($0)) of capacity" }
            )
            HStack(alignment: .bottom, spacing: Self.gap) {
                ForEach(cores, id: \.logicalId) { core in
                    CoreBar(core: core, color: color, width: Self.barWidth)
                }
            }
            .frame(maxHeight: .infinity)
        }
        .frame(width: Self.width(cores: cores.count), alignment: .leading)
        .tile()
        .help("\(tier.name), cluster \(cluster.clusterId): load \(Format.percent(cluster.loadPct))"
            + (cluster.activePct.map { ", active \(Format.percent($0))" } ?? "")
            + (cluster.activePct == nil ? "" : ", \(Format.mhz(cluster.freqMhz))")
            + (tier.maxFreqMhz.map { " of \($0) MHz" } ?? "")
            + (cluster.capacityPct.map {
                "\nCapacity used: \(Format.percent($0)). That is load × frequency ÷ top frequency, "
                    + "so a core busy at half speed counts as half."
            } ?? ""))
    }
}

private struct CoreBar: View {
    let core: CoreSample
    let color: Color
    let width: CGFloat

    var body: some View {
        let pct = min(max(core.totalPct, 0), 100)
        VStack(spacing: 2) {
            GeometryReader { geo in
                ZStack(alignment: .bottom) {
                    RoundedRectangle(cornerRadius: 3).fill(.quaternary)
                    RoundedRectangle(cornerRadius: 3)
                        .fill(color.gradient)
                        .frame(height: geo.size.height * pct / 100)
                }
            }
            Text("\(Int(core.totalPct.rounded()))")
                .font(.system(size: 9).monospacedDigit())
                .foregroundStyle(.secondary)
                .minimumScaleFactor(0.7)
                .lineLimit(1)
        }
        .frame(width: width)
        .help("cpu\(core.logicalId): \(Format.percent(core.totalPct))"
            + (core.activePct.map { " · \(Format.mhz(core.freqMhz)) · active \(Format.percent($0))" } ?? ""))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("cpu \(core.logicalId)")
        .accessibilityValue("\(Int(core.totalPct.rounded())) percent, \(Format.mhz(core.freqMhz))")
    }
}

/// GPU active residency as one bar, with its clock, power and temperature.
private struct GpuTile: View {
    static let width: CGFloat = 72
    let snapshot: Snapshot

    var body: some View {
        let gpu = snapshot.gpu
        VStack(alignment: .leading, spacing: 6) {
            TileHeader(
                color: TierStyle.gpu,
                title: "GPU",
                detail: gpu.map { Format.clock($0.freqMhz, active: nil) } ?? "unavailable"
            )
            if let gpu {
                HStack(alignment: .bottom, spacing: 6) {
                    LevelBar(fraction: gpu.activePct / 100, color: TierStyle.gpu, label: "\(Int(gpu.activePct.rounded()))%")
                    VStack(alignment: .leading, spacing: 1) {
                        Spacer(minLength: 0)
                        if let w = snapshot.power?.gpuW {
                            Text(Format.watts(w))
                        }
                        if let t = snapshot.temps?.gpuC {
                            Text(String(format: "%.0f °C", t))
                        }
                    }
                    .font(.system(size: 9).monospacedDigit())
                    .foregroundStyle(.secondary)
                }
                .frame(maxHeight: .infinity)
            } else {
                Spacer()
            }
        }
        .frame(width: Self.width, alignment: .leading)
        .tile()
        .help(gpu.map { g in
            var text = "GPU active \(Format.percent(g.activePct)) · \(Format.mhz(g.freqMhz))"
            if let w = snapshot.power?.gpuW { text += " · \(Format.watts(w))" }
            if let t = snapshot.temps?.gpuC { text += String(format: " · %.0f °C", t) }
            return text
        } ?? (snapshot.powerUnavailableReason ?? ""))
    }
}

/// RAM and swap use as two bars, with memory pressure as the headline.
private struct MemoryTile: View {
    static let width: CGFloat = 84
    let memory: MemoryInfo?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            TileHeader(
                color: TierStyle.memory,
                title: "Memory",
                detail: memory?.pressurePct.map { "pressure \($0)%" } ?? "unavailable"
            )
            if let m = memory {
                HStack(alignment: .bottom, spacing: 10) {
                    UsageBar(label: "RAM", used: m.ramUsed, total: m.ramTotal, color: TierStyle.memory)
                    UsageBar(label: "Swap", used: m.swapUsed, total: m.swapTotal, color: .orange)
                }
                .frame(maxHeight: .infinity)
            } else {
                Spacer()
            }
        }
        .frame(width: Self.width, alignment: .leading)
        .tile()
        .help(memory.map {
            "RAM \(Format.gigabytes($0.ramUsed)) of \(Format.gigabytes($0.ramTotal)) · "
                + "swap \(Format.gigabytes($0.swapUsed)) of \(Format.gigabytes($0.swapTotal))"
        } ?? "Memory figures come from IOReport, which is unavailable")
    }
}

private struct UsageBar: View {
    let label: String
    let used: UInt64
    let total: UInt64
    let color: Color

    var body: some View {
        LevelBar(fraction: total > 0 ? Double(used) / Double(total) : 0, color: color, label: label)
    }
}

/// A vertical bar filled to `fraction`, with a caption under it.
private struct LevelBar: View {
    let fraction: Double
    let color: Color
    let label: String

    var body: some View {
        let fraction = min(max(fraction, 0), 1)
        VStack(spacing: 2) {
            GeometryReader { geo in
                ZStack(alignment: .bottom) {
                    RoundedRectangle(cornerRadius: 3).fill(.quaternary)
                    RoundedRectangle(cornerRadius: 3)
                        .fill(color.gradient)
                        .frame(height: geo.size.height * fraction)
                }
            }
            Text(label)
                .font(.system(size: 9).monospacedDigit())
                .foregroundStyle(.secondary)
                .minimumScaleFactor(0.7)
                .lineLimit(1)
        }
        .frame(width: 22)
    }
}

/// Chip power: the headline, a five-minute sparkline and the breakdown.
private struct PowerTile: View {
    static let width: CGFloat = 124
    let snapshot: Snapshot
    let history: SystemHistory

    var body: some View {
        let power = snapshot.power
        VStack(alignment: .leading, spacing: 4) {
            TileHeader(
                color: .orange,
                title: "Power",
                detail: power == nil ? "unavailable" : (["chip"] + fanText).joined(separator: " · ")
            )
            if let p = power {
                Text(Format.watts(p.chipW))
                    .font(.title3.weight(.semibold))
                    .monospacedDigit()
                TrendGraph(history: history, lines: TrendGraph.Line.of(.power), least: TrendGraph.least(.power))
                    .frame(maxHeight: .infinity)
                Grid(alignment: .leading, horizontalSpacing: 6, verticalSpacing: 0) {
                    GridRow {
                        Text("CPU \(ProcessFormat.cpuWatts(p))")
                            .foregroundStyle(ProcessFormat.cpuPowerNote(p) == nil ? Color.secondary : Color.orange)
                        Text("GPU \(Format.watts(p.gpuW))")
                    }
                    GridRow {
                        Text("ANE \(Format.watts(p.aneW))")
                        Text("DRAM \(Format.watts(p.ramW))")
                    }
                }
                .font(.system(size: 9).monospacedDigit())
                .foregroundStyle(.secondary)
            } else {
                Spacer()
            }
        }
        .frame(width: Self.width, alignment: .leading)
        .tile()
        .help(power.map { p in
            var text = "Chip \(Format.watts(p.chipW))"
            if let s = p.systemW { text += " · whole system \(Format.watts(s))" }
            if let t = snapshot.temps?.cpuC { text += String(format: " · CPU %.0f °C", t) }
            for fan in snapshot.fans {
                text += " · \(fan.name) \(fan.rpm)" + (fan.maxRpm.map { " of \($0)" } ?? "") + " rpm"
            }
            if let note = ProcessFormat.cpuPowerNote(p) { text += "\n" + note }
            return text
        } ?? (snapshot.powerUnavailableReason ?? ""))
    }

    /// The fastest fan (the one you hear), or nothing on fanless Macs.
    private var fanText: [String] {
        snapshot.fans.map(\.rpm).max().map { ["fan \($0) rpm"] } ?? []
    }
}

/// Two rates, in and out, above their last five minutes. Half a tile high,
/// so network and disk share one place.
private struct TrafficTile: View {
    static let width: CGFloat = 116
    let tile: Tile
    let title: String
    /// Nil when macOS didn't say.
    let rates: (first: Double, second: Double)?
    /// What the two are called: arrows, or R and W.
    let names: (first: String, second: String)
    let history: SystemHistory
    var warns = false
    let help: String

    static func network(_ s: Snapshot, _ history: SystemHistory) -> Self {
        Self(
            tile: .network, title: "Network", rates: s.network.map { ($0.inPerS, $0.outPerS) }, names: ("↓", "↑"),
            history: history,
            help: "Received and sent over Wi-Fi and Ethernet, without traffic within this Mac"
        )
    }

    static func disk(_ s: Snapshot, _ history: SystemHistory) -> Self {
        Self(
            tile: .disk, title: "Disk", rates: s.disk.map { ($0.readPerS, $0.writtenPerS) }, names: ("R", "W"),
            history: history, warns: s.disk?.drives.contains { $0.health?.warning == true } ?? false,
            help: "Read and written on all drives" + (s.disk?.drives.first.map { "\n\($0.name): \($0.summary)" } ?? "")
        )
    }

    var body: some View {
        let lines = TrendGraph.Line.of(tile)
        VStack(alignment: .leading, spacing: 3) {
            TileHeader(color: lines[0].color, title: title, warns: warns)
            if let rates {
                HStack(spacing: 0) {
                    rate(names.first, rates.first, lines[0].color)
                    rate(names.second, rates.second, lines[1].color)
                }
                .font(.system(size: 9).monospacedDigit())
                TrendGraph(history: history, lines: lines, least: TrendGraph.least(tile))
                    .frame(maxHeight: .infinity)
            } else {
                Text("unavailable").font(.caption2).foregroundStyle(.secondary)
            }
        }
        .frame(width: Self.width, alignment: .leading)
        .tile()
        .help(help)
    }

    private func rate(_ name: String, _ value: Double, _ color: Color) -> some View {
        HStack(spacing: 2) {
            Text(name).foregroundStyle(color).fontWeight(.semibold)
            Text(ProcessFormat.rate(value)).foregroundStyle(.secondary)
        }
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Charge as a bar, and what the battery is doing.
private struct BatteryTile: View {
    static let width: CGFloat = 84
    let battery: BatteryInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            TileHeader(color: TierStyle.battery, title: "Battery", detail: battery.shortSummary, warns: battery.isLow)
            HStack(alignment: .bottom, spacing: 6) {
                LevelBar(
                    fraction: battery.chargePct / 100, color: battery.isLow ? .red : TierStyle.battery,
                    label: Format.percent(battery.chargePct)
                )
                VStack(alignment: .leading, spacing: 1) {
                    Spacer(minLength: 0)
                    if let minutes = battery.minutesLeft, battery.state != .idle {
                        Text(ProcessFormat.uptime(ms: UInt64(minutes) * 60_000))
                    }
                    if let watts = battery.watts, battery.state != .idle { Text(watts) }
                }
                .font(.system(size: 9).monospacedDigit())
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            .frame(maxHeight: .infinity)
        }
        .frame(width: Self.width, alignment: .leading)
        .tile()
        .help(([battery.summary] + [battery.timeLeft].compactMap(\.self)).joined(separator: " · "))
    }
}
