import SwiftUI

/// Number formats for the tiles, graph and status bar. Process cells use
/// `ProcessFormat` in MetronKit.
enum Format {
    static func mhz(_ value: UInt32?) -> String {
        value.map { "\($0) MHz" } ?? "idle"
    }

    static func ghz(_ value: UInt32) -> String {
        String(format: "%.1f GHz", Double(value) / 1000)
    }

    /// "2.7 GHz · 42%" or "idle".
    static func clock(_ mhz: UInt32?, active: Double?) -> String {
        guard let mhz else { return "idle" }
        let freq = ghz(mhz)
        guard let active else { return freq }
        return "\(freq) · \(Int(active.rounded()))%"
    }

    static func percent(_ v: Double) -> String {
        "\(Int(v.rounded()))%"
    }

    static func watts(_ w: Double) -> String {
        w < 10 ? String(format: "%.1f W", w) : String(format: "%.0f W", w)
    }

    /// Binary GB with one decimal: "19.8 GB".
    static func gigabytes(_ bytes: UInt64) -> String {
        String(format: "%.1f GB", Double(bytes) / 1_073_741_824)
    }
}

/// One colour per core tier, shared by the graph, the tiles and the
/// inspector. Tiers are indexed fastest first, as `Snapshot.tiers` lists them.
enum TierStyle {
    private static let palette: [Color] = [.red, .blue, .green, .teal]

    static func color(_ tier: Int) -> Color {
        palette[tier % palette.count]
    }

    static func color(_ tier: UInt32) -> Color {
        color(Int(tier))
    }

    /// Colours for the graph's other series.
    static let total = Color.primary
    static let memory = Color.purple
    static let gpu = Color.cyan
    static let received = Color.teal
    static let sent = Color.pink
    static let read = Color.indigo
    static let written = Color.brown
    static let battery = Color.green
    static let pinned: [Color] = [.orange, .pink, .mint, .brown, .indigo, .yellow]
}

/// The Timeline's lines of processes. Checked for colour blindness in this
/// order, in light and dark; none is a tier's colour.
enum LineStyle {
    private static let palette: [(light: UInt32, dark: UInt32)] = [
        (0x00B894, 0x00A888), (0xF2A600, 0xD28E05), (0x6A4CE2, 0x9887EF), (0xEE7FAC, 0xE24D8B), (0x008A17, 0x0AAC23),
    ]
    private static let colors: [Color] = palette.map { light, dark in
        Color(nsColor: NSColor(name: nil) { look in
            look.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? rgb(dark) : rgb(light)
        })
    }

    static func color(_ slot: Int) -> Color { colors[slot % colors.count] }

    private static func rgb(_ hex: UInt32) -> NSColor {
        func part(_ shift: UInt32) -> CGFloat { CGFloat(hex >> shift & 0xFF) / 255 }
        return NSColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: 1)
    }
}

/// The rounded container every tile in the top band uses.
struct TileBackground: ViewModifier {
    static let padding: CGFloat = 8

    func body(content: Content) -> some View {
        content
            .padding(Self.padding)
            .frame(maxHeight: .infinity, alignment: .top)
            .background(.quaternary.opacity(0.45), in: .rect(cornerRadius: 8))
    }
}

extension View {
    func tile() -> some View { modifier(TileBackground()) }
}
