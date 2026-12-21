import MetronKit
import SwiftUI

/// The compact tiles to the right of the graph: one per cluster (fastest
/// tier first), then GPU, memory and power.
struct TilesRow: View {
    let snapshot: Snapshot
    let history: SystemHistory

    private static let spacing: CGFloat = 8

    /// How wide the row is: every tile has a fixed width.
    static func width(for snapshot: Snapshot) -> CGFloat {
        let clusters = snapshot.tiers.flatMap { snapshot.clusters(inTier: $0) }
            .map { ClusterTile.width(cores: snapshot.cores(inCluster: $0).count) }
        let tiles = (clusters + [GpuTile.width, MemoryTile.width, PowerTile.width])
            .map { $0 + 2 * TileBackground.padding }
        return tiles.reduce(0, +) + CGFloat(tiles.count - 1) * spacing
    }

    var body: some View {
        HStack(spacing: Self.spacing) {
            ForEach(snapshot.tiers, id: \.index) { tier in
                let clusters = snapshot.clusters(inTier: tier)
                ForEach(clusters, id: \.clusterId) { cluster in
                    ClusterTile(
                        snapshot: snapshot, tier: tier, cluster: cluster,
                        numbered: clusters.count > 1
                    )
                }
            }
            GpuTile(snapshot: snapshot)
            MemoryTile(memory: snapshot.memory)
            PowerTile(snapshot: snapshot, history: history)
        }
    }
}

/// Tile header: a coloured dot, a title and a detail line.
private struct TileHeader: View {
    let color: Color
    let title: String
    let detail: String
    /// A second detail line.
    var note: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Circle().fill(color).frame(width: 7, height: 7)
                Text(title).font(.caption.weight(.semibold)).lineLimit(1)
            }
            Text(detail)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .monospacedDigit()
                .lineLimit(1)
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
    /// Show the cluster number (the tier has more than one).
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
                Sparkline(history: history)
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

/// Chip watts over the last five minutes, from zero to the peak. Plain paths,
/// because Swift Charts was the largest part of the app's main-thread time.
private struct Sparkline: View {
    let history: SystemHistory

    var body: some View {
        Canvas { context, size in
            let values = history.points.compactMap { p in p.chipW.map { (time: p.time, value: $0) } }
            guard let end = history.points.last?.time else { return }
            let points = SparklineShape.points(
                values, end: end, window: Double(SystemHistory.capacity),
                top: (values.map(\.value).max() ?? 0) * 1.05, size: size
            ).map { CGPoint(x: $0.x, y: size.height - $0.y) } // y grows downwards here
            guard let first = points.first, let last = points.last else { return }
            var line = Path()
            line.addLines(points)
            var area = line
            area.addLine(to: CGPoint(x: last.x, y: size.height))
            area.addLine(to: CGPoint(x: first.x, y: size.height))
            area.closeSubpath()
            context.fill(area, with: .color(.orange.opacity(0.18)))
            context.stroke(line, with: .color(.orange), lineWidth: 1.2)
        }
        .accessibilityHidden(true)
    }
}
