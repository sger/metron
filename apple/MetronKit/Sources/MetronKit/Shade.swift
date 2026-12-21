/// How strongly a cell is shaded: the more a process uses, the stronger. The
/// scale is fixed, so a shade means the same amount on any day and any Mac.
public enum Shade {
    /// 0 is none, this is the strongest.
    public static let strongest = 5

    private static let mb = 1_048_576.0

    /// The least that earns shades 1 to 5.
    private static func steps(_ column: ProcessColumn) -> [Double] {
        switch column {
        // 100 is one whole core.
        case .cpu, .cpuAvg, .topTier: [5, 25, 50, 100, 400]
        case .gpu: [2, 10, 25, 50, 80]
        case .footprint: [512 * mb, 1024 * mb, 2048 * mb, 4096 * mb, 8192 * mb]
        case .diskIO, .network: [0.1 * mb, mb, 10 * mb, 100 * mb, 1024 * mb]
        case .energy: [0.1, 0.5, 1, 3, 10]
        default: []
        }
    }

    public static func of(_ column: ProcessColumn, _ r: ProcessRow) -> Int {
        let value: Double? = switch column {
        case .cpu: r.cpuPct
        case .cpuAvg: r.cpuAvgPct
        case .topTier: r.topTierCpuPct
        case .gpu: r.gpuPct
        case .footprint: r.footprintBytes.map { Double($0) }
        case .diskIO: diskPerSecond(r)
        case .network: networkPerSecond(r)
        case .energy: r.powerW
        default: nil
        }
        guard let value else { return 0 }
        return steps(column).count { value >= $0 }
    }
}
