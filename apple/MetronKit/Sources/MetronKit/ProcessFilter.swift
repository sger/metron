import Foundation

/// What the search field says. Words must all match, in any order:
///
/// - `chrome` in the name, app, script, path or user, or the start of a PID
/// - `app:safari`, `name:`, `user:`, `path:` in just that one
/// - `cpu:>50`, `gpu:>0`, `mem:>1g`, `disk:>5m`, `net:>100k` compare a figure
/// - `!renderer` leaves matches out, with any of the above
/// - `"two words"` belong together
///
/// Something that isn't finished yet, like `cpu:>`, changes nothing.
public struct ProcessFilter: Equatable, Sendable {
    enum Field: String { case app, name, user, path }

    enum Figure: String {
        case cpu, gpu, mem, disk, net

        func value(_ r: ProcessRow) -> Double? {
            switch self {
            case .cpu: r.cpuPct
            case .gpu: r.gpuPct
            case .mem: r.footprintBytes.map { Double($0) }
            case .disk: diskPerSecond(r)
            case .net: networkPerSecond(r)
            }
        }
    }

    enum Comparison: String, CaseIterable {
        // Longest first: ">=" also starts with ">".
        case atLeast = ">=", atMost = "<=", above = ">", below = "<", equal = "="

        func holds(_ a: Double, _ b: Double) -> Bool {
            switch self {
            case .atLeast: a >= b
            case .atMost: a <= b
            case .above: a > b
            case .below: a < b
            case .equal: a == b
            }
        }
    }

    enum Term: Equatable {
        case word(String)
        case field(Field, String)
        case figure(Figure, Comparison, Double)
    }

    struct Condition: Equatable {
        var term: Term
        var excludes: Bool
    }

    let conditions: [Condition]

    public init(_ text: String) {
        conditions = Self.words(text).compactMap(Self.condition)
    }

    /// Everything matches.
    public var isEmpty: Bool { conditions.isEmpty }

    /// It compares a figure that is only read when something needs it.
    public var needsGpu: Bool { uses(.gpu) }
    public var needsNetwork: Bool { uses(.net) }

    private func uses(_ figure: Figure) -> Bool {
        conditions.contains { if case .figure(figure, _, _) = $0.term { true } else { false } }
    }

    /// `app` is the name of the app it belongs to.
    public func matches(_ row: ProcessRow, app: String? = nil) -> Bool {
        conditions.allSatisfy { Self.matches($0.term, row, app) != $0.excludes }
    }

    private static func matches(_ term: Term, _ row: ProcessRow, _ app: String?) -> Bool {
        func has(_ text: String?, _ word: String) -> Bool {
            text?.range(of: word, options: .caseInsensitive) != nil
        }
        switch term {
        case .word(let word):
            return has(row.name, word) || has(row.user, word) || has(app, word) || has(row.script, word)
                || has(row.path, word) || (word.allSatisfy(\.isASCIIDigit) && String(row.pid).hasPrefix(word))
        case .field(let field, let word):
            return switch field {
            // A process on its own is its own app.
            case .app: has(app ?? row.name, word)
            case .name: has(row.name, word) || has(row.script, word)
            case .user: has(row.user, word)
            case .path: has(row.path, word)
            }
        case .figure(let figure, let comparison, let limit):
            return figure.value(row).map { comparison.holds($0, limit) } ?? false
        }
    }

    // MARK: Parsing

    /// Split at spaces, except inside quotes. The quotes go.
    private static func words(_ text: String) -> [String] {
        var words: [String] = []
        var word = ""
        var quoted = false
        for c in text {
            if c == "\"" || c == "“" || c == "”" {
                quoted.toggle()
            } else if c.isWhitespace, !quoted {
                words.append(word)
                word = ""
            } else {
                word.append(c)
            }
        }
        words.append(word)
        return words.filter { !$0.isEmpty }
    }

    private static func condition(_ text: String) -> Condition? {
        var word = text[...]
        let excludes = word.first == "!"
        if excludes { word = word.dropFirst() }
        guard !word.isEmpty else { return nil }
        if let colon = word.firstIndex(of: ":") {
            let key = word[..<colon].lowercased()
            let value = word[word.index(after: colon)...]
            if let field = Field(rawValue: key) {
                return value.isEmpty ? nil : Condition(term: .field(field, String(value)), excludes: excludes)
            }
            if let figure = Figure(rawValue: key) {
                let comparison = Comparison.allCases.first { value.hasPrefix($0.rawValue) }
                let digits = value.dropFirst(comparison?.rawValue.count ?? 0)
                guard let limit = number(digits, isPercent: figure == .cpu || figure == .gpu) else { return nil }
                return Condition(term: .figure(figure, comparison ?? .atLeast, limit), excludes: excludes)
            }
        }
        return Condition(term: .word(String(word)), excludes: excludes)
    }

    /// `50`, `50%`, `1.5g`, `1,5gb`. A size without a unit is in megabytes.
    private static func number(_ text: Substring, isPercent: Bool) -> Double? {
        let digits = text.prefix { $0.isASCIIDigit || $0 == "." || $0 == "," }
        guard let value = Double(digits.replacing(",", with: ".")) else { return nil }
        if isPercent { return value }
        let power: Double? = switch text.dropFirst(digits.count).lowercased() {
        case "b": 0
        case "k", "kb": 1
        case "", "m", "mb": 2
        case "g", "gb": 3
        case "t", "tb": 4
        default: nil
        }
        return power.map { value * pow(1024, $0) }
    }
}

private extension Character {
    var isASCIIDigit: Bool { isASCII && isNumber }
}
