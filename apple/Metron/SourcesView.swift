import AppKit
import MetronKit
import SwiftUI

/// Help › What Metron Can Read Here.
struct SourcesView: View {
    let model: MetronModel

    var body: some View {
        if let snapshot = model.snapshot, let topology = model.topology {
            let report = SourceReport(snapshot, topology: topology)
            SourcesList(report: report) {
                report.text(
                    version: AboutThisMac.metron, model: AboutThisMac.model, macOS: AboutThisMac.macOS,
                    chip: topology.chip
                )
            }
        } else if let error = model.error {
            ContentUnavailableView("Metron can’t read anything", systemImage: "exclamationmark.triangle", description: Text(error))
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

struct SourcesList: View {
    let report: SourceReport
    let text: () -> String
    @State private var copied = false

    var body: some View {
        VStack(spacing: 0) {
            List(report.lines) { line in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    icon(line.state).frame(width: 18)
                    Text(line.name).frame(width: 170, alignment: .leading)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(line.state.text)
                        if !line.detail.isEmpty {
                            Text(line.detail)
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .padding(.vertical, 1)
                .accessibilityElement(children: .combine)
            }
            Divider()
            HStack {
                Text("Something missing or wrong? Copy this into a bug report. It has no process or user names.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button(copied ? "Copied" : "Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text(), forType: .string)
                    copied = true
                }
            }
            .padding(12)
        }
    }

    private func icon(_ state: SourceReport.State) -> some View {
        let (name, color): (String, Color) = switch state {
        case .works: ("checkmark.circle.fill", .green)
        case .partly: ("exclamationmark.circle.fill", .orange)
        case .fails: ("xmark.circle.fill", .red)
        case .absent: ("minus.circle", .secondary)
        case .waiting: ("clock", .secondary)
        }
        return Image(systemName: name).foregroundStyle(color).accessibilityHidden(true)
    }
}

/// For the first line of a bug report.
enum AboutThisMac {
    static let metron = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"

    static let macOS: String = {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        return "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)"
    }()

    /// Such as `Mac16,11`.
    static let model: String = {
        var size = 0
        guard sysctlbyname("hw.model", nil, &size, nil, 0) == 0, size > 0 else { return "?" }
        var bytes = [UInt8](repeating: 0, count: size)
        guard sysctlbyname("hw.model", &bytes, &size, nil, 0) == 0 else { return "?" }
        return String(decoding: bytes.prefix { $0 != 0 }, as: UTF8.self)
    }()
}
