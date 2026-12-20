import SwiftUI

/// Number formats for the core grid and status bar. Process cells use
/// `ProcessFormat` in MetronKit.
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
