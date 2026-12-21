/// The process grid's column widths. A wide window stretches every column by
/// the same factor, always starting from the widths the user chose. Letting
/// AppKit resize them one step at a time loses a little of the Name column
/// with every change of the window, until it is too narrow to read.
public struct ColumnWidths: Equatable, Sendable {
    /// How far a wide window stretches the columns; beyond it the rest of
    /// the window stays empty, as numbers far apart are hard to follow.
    public static let maxStretch = 1.6
    /// The narrowest a column can be.
    public static let minimum: [ProcessColumn: Double] = [.name: 120]
    public static let defaultMinimum = 36.0

    /// Only the columns the user resized.
    public private(set) var chosen: [ProcessColumn: Double]
    private let defaults: [ProcessColumn: Double]

    public init(defaults: [ProcessColumn: Double], chosen: [ProcessColumn: Double] = [:]) {
        self.defaults = defaults
        self.chosen = chosen.mapValues { $0.isFinite ? $0 : 0 }
    }

    private func base(_ column: ProcessColumn) -> Double {
        max(chosen[column] ?? defaults[column] ?? 64, Self.minimum[column] ?? Self.defaultMinimum)
    }

    /// 1 when the columns fill `available` or don't fit (the grid scrolls
    /// sideways then), more when there is room to spare.
    public func stretch(_ visible: [ProcessColumn], spacing: Double, available: Double) -> Double {
        let columns = visible.reduce(0) { $0 + base($1) }
        guard columns > 0 else { return 1 }
        return min(max((available - spacing * Double(visible.count)) / columns, 1), Self.maxStretch)
    }

    public func width(_ column: ProcessColumn, stretch: Double) -> Double {
        (base(column) * stretch).rounded(.down)
    }

    /// The user dragged a column to `width` while it was stretched.
    public mutating func choose(_ width: Double, for column: ProcessColumn, stretch: Double) {
        chosen[column] = width / max(stretch, 1)
    }
}
