import MetronKit
import SwiftUI

/// The files and folders a process has open. Like the command line they are
/// read only when the user asks, and forgotten when they select something
/// else.
struct OpenFilesSection: View {
    let read: @Sendable () -> OpenFiles?
    @State var open: OpenFiles?
    @State var search = ""
    @State private var isMissing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Open files").font(.headline)
                Spacer()
                if open != nil {
                    Button("Refresh", systemImage: "arrow.clockwise", action: show)
                        .labelStyle(.iconOnly)
                        .help("Read them again")
                    Button("Copy", action: copy)
                        .help("Copy the paths listed below")
                    Button("Hide") { (open, search) = (nil, "") }
                } else {
                    Button("Show", action: show)
                        .help("Metron reads them only now and doesn't keep them")
                }
            }
            .controlSize(.small)
            if let open {
                Text(open.summary)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .help("Sockets and pipes are only counted. Libraries it has loaded aren't listed.")
                if !open.files.isEmpty { list(open.matching(search), of: open.files.count) }
            } else if isMissing {
                Text("macOS doesn't show them.").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private func list(_ files: [OpenFile], of count: Int) -> some View {
        if count > 5 {
            TextField("Search paths", text: $search)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
        }
        if files.isEmpty {
            Text("No path has this in it.").font(.caption).foregroundStyle(.secondary)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(files) { FileRow(file: $0) }
                }
            }
            .frame(height: min(CGFloat(files.count) * FileRow.height, 260))
        }
    }

    private func show() {
        Task {
            let found = await Task.detached { [read] in read() }.value
            (open, isMissing) = (found, found == nil)
        }
    }

    private func copy() {
        guard let open else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(open.matching(search).map(\.path).joined(separator: "\n"), forType: .string)
    }
}

private struct FileRow: View {
    let file: OpenFile
    static let height: CGFloat = 32

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 14)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 5) {
                    Text(file.name).lineLimit(1).truncationMode(.middle)
                    if let note = file.note {
                        Text(note).foregroundStyle(file.deleted ? .orange : .secondary).fixedSize()
                    }
                }
                Text(file.folder).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
            }
            Spacer(minLength: 0)
            if canReveal {
                Button("Reveal in Finder", systemImage: "arrow.forward.circle.fill", action: reveal)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .help("Reveal in Finder")
            }
        }
        .font(.caption)
        .frame(height: Self.height)
        .help(file.path)
        .contextMenu {
            Button("Reveal in Finder", action: reveal).disabled(!canReveal)
            Button("Copy Path") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(file.path, forType: .string)
            }
        }
    }

    private var canReveal: Bool { !file.deleted && file.kind != .device }

    private func reveal() {
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: file.path)])
    }

    private var symbol: String {
        switch file.kind {
        case .file: "doc"
        case .folder, .workingFolder: "folder"
        case .device: "gearshape"
        }
    }
}
