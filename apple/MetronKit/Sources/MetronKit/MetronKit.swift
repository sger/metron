// Conveniences over the generated UniFFI types (Generated/metron_ffi.swift).

extension Topology {
    /// The fastest tier's name on Macs with exactly two tiers, where macOS's
    /// per-process "P-core" time says how much ran on it; nil otherwise.
    public var splitTierName: String? {
        tiers.count == 2 ? tiers.first?.name : nil
    }
}

extension Snapshot {
    /// The cores of one tier, in logical-id order.
    public func cores(inTier tier: TierInfo) -> [CoreSample] {
        cores.filter { $0.tier == tier.index }
    }

    /// The clusters of one tier, in cluster-id order.
    public func clusters(inTier tier: TierInfo) -> [ClusterSample] {
        clusters.filter { $0.tier == tier.index }
    }

    /// The cores of one cluster, in logical-id order.
    public func cores(inCluster cluster: ClusterSample) -> [CoreSample] {
        cores.filter { $0.clusterId == cluster.clusterId && $0.tier == cluster.tier }
    }

    /// Why power figures are missing, or nil when they are available.
    public var powerUnavailableReason: String? {
        if case .unavailable(let reason) = powerStatus { return reason }
        return nil
    }
}
