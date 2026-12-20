import MetronKit
import SwiftUI

/// One group per core tier (fastest first, names from sysctl), one column of
/// bars per cluster, one bar per core.
struct CoreGridView: View {
    let snapshot: Snapshot

    var body: some View {
        HStack(alignment: .top, spacing: 24) {
            ForEach(snapshot.tiers, id: \.index) { tier in
                TierView(snapshot: snapshot, tier: tier)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct TierView: View {
    let snapshot: Snapshot
    let tier: TierInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text("\(tier.name) · \(tier.coreCount) cores")
                    .font(.headline)
                Text(Format.activity(load: tier.loadPct, mhz: tier.freqMhz, active: tier.activePct))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
            HStack(alignment: .bottom, spacing: 14) {
                let clusters = snapshot.clusters(inTier: tier)
                ForEach(clusters, id: \.clusterId) { cluster in
                    ClusterView(
                        snapshot: snapshot,
                        cluster: cluster,
                        showHeader: clusters.count > 1
                    )
                }
            }
        }
    }
}

private struct ClusterView: View {
    let snapshot: Snapshot
    let cluster: ClusterSample
    let showHeader: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if showHeader {
                Text("Cluster \(cluster.clusterId) · \(Format.mhz(cluster.freqMhz))")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
            HStack(alignment: .bottom, spacing: 4) {
                ForEach(snapshot.cores(inCluster: cluster), id: \.logicalId) { core in
                    CoreBar(core: core)
                }
            }
        }
    }
}

private struct CoreBar: View {
    let core: CoreSample
    private let barHeight: CGFloat = 120

    var body: some View {
        VStack(spacing: 3) {
            Text(core.freqMhz.map { Format.ghz($0) } ?? " ")
                .font(.system(size: 9))
                .foregroundStyle(.secondary)
            ZStack(alignment: .bottom) {
                RoundedRectangle(cornerRadius: 3)
                    .fill(.quaternary)
                RoundedRectangle(cornerRadius: 3)
                    .fill(Format.color(forLoad: core.totalPct))
                    .frame(height: barHeight * min(max(core.totalPct, 0), 100) / 100)
            }
            .frame(width: 26, height: barHeight)
            .animation(.easeOut(duration: 0.35), value: core.totalPct)
            Text("\(Int(core.totalPct.rounded()))%")
                .font(.caption2)
                .monospacedDigit()
            Text("cpu\(core.logicalId)")
                .font(.system(size: 9))
                .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("cpu \(core.logicalId)")
        .accessibilityValue("\(Int(core.totalPct.rounded())) percent, \(Format.mhz(core.freqMhz))")
    }
}

enum Format {
    static func mhz(_ value: UInt32?) -> String {
        value.map { "\($0) MHz" } ?? "idle"
    }

    static func ghz(_ value: UInt32) -> String {
        String(format: "%.1f", Double(value) / 1000)
    }

    static func activity(load: Double, mhz: UInt32?, active: Double?) -> String {
        var parts = ["load \(Int(load.rounded()))%"]
        if let active {
            parts.append("active \(Int(active.rounded()))%")
            parts.append(Self.mhz(mhz))
        }
        return parts.joined(separator: " · ")
    }

    static func color(forLoad pct: Double) -> Color {
        switch pct {
        case ..<60: .accentColor
        case ..<85: .orange
        default: .red
        }
    }
}
