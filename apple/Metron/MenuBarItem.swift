import AppKit
import MetronKit
import SwiftUI

/// The menu-bar item's switch in Settings › General.
enum MenuBarItem {
    static let key = "showMenuBarItem"
    static var isOn: Bool { UserDefaults.standard.bool(forKey: key) }
}

/// In the menu bar: an icon, orange after a spike and red after an alert,
/// and the CPU load.
struct MenuBarLabel: View {
    let model: MetronModel

    var body: some View {
        HStack(spacing: 3) {
            Image(nsImage: Self.icon(model.attention))
            Text(model.menuBarCpu.map { "\($0)%" } ?? "–").monospacedDigit()
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Metron, CPU \(model.menuBarCpu.map { "\($0)%" } ?? "unknown")")
    }

    /// The menu bar draws template images in its own colour, so a coloured
    /// one must not be a template.
    static func icon(_ attention: MenuBarActivity.Attention?) -> NSImage {
        if let icon = icons[attention] { return icon }
        let icon = makeIcon(attention)
        icons[attention] = icon
        return icon
    }

    /// A new image, even of the same symbol, makes macOS redraw the item.
    private static var icons: [MenuBarActivity.Attention?: NSImage] = [:]

    private static func makeIcon(_ attention: MenuBarActivity.Attention?) -> NSImage {
        let color: NSColor? = switch attention {
        case .alert: .systemRed
        case .spike: .systemOrange
        case nil: nil
        }
        var style = NSImage.SymbolConfiguration(pointSize: 13, weight: .medium)
        if let color { style = style.applying(.init(paletteColors: [color])) }
        let image = NSImage(systemSymbolName: "cpu", accessibilityDescription: nil)?
            .withSymbolConfiguration(style) ?? NSImage()
        image.isTemplate = color == nil
        return image
    }
}

/// The panel under the menu-bar item.
struct MenuBarPanel: View {
    let model: MetronModel
    let recorder: BackgroundRecorder
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    @State private var panel: NSWindow?
    /// The panel's views stay alive while it is closed. Reading the model only
    /// while it is open keeps them from being laid out again every tick.
    @State private var isOpen = false
    /// What a closed panel shows, so that it opens at its full size.
    @State private var held: Snapshot?
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        let snapshot = isOpen ? model.snapshot : held ?? model.snapshot
        MenuBarPanelContent(
            snapshot: snapshot, error: model.error, recent: model.activity.recent,
            recorder: recorder.status, problem: recorder.problem,
            open: open
        )
        .background(PanelWatcher { window, isVisible in
            panel = window
            isOpen = isVisible
            model.markActivitySeen()
            if isVisible { Task { await recorder.refresh() } }
        })
        .onChange(of: snapshot?.takenAtMs) { held = snapshot }
    }

    private func open(_ target: MenuBarPanelContent.Target) {
        panel?.close()
        if target == .quit { return NSApp.terminate(nil) }
        // First, so the window opens in front with the app's own menus.
        AppDelegate.showInDock()
        switch target {
        case .main: openWindow(id: "main")
        case .app(let app):
            openWindow(id: "main")
            model.select(app)
        case .timeline: openWindow(id: "timeline")
        case .event(let event): showInTimeline(event)
        case .settings: openSettings()
        case .quit: break
        }
        NSApp.activate()
    }
}

struct MenuBarPanelContent: View {
    enum Target: Equatable {
        case main, timeline, settings, quit
        /// The main window with this one selected.
        case app(BusyApp)
        /// The Timeline at a spike or an alert.
        case event(MetronEvent)
    }

    let snapshot: Snapshot?
    var error: String?
    let recent: [MetronEvent]
    let recorder: AgentStatus?
    var problem: AgentStatus.Problem?
    var open: (Target) -> Void = { _ in }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let snapshot {
                figures(snapshot)
                Divider()
                apps(busiestApps(snapshot, limit: 5))
            } else {
                Text(error ?? "Sampling…").foregroundStyle(.secondary)
            }
            Divider()
            events
            Divider()
            HStack(spacing: 6) {
                Image(systemName: recording.symbol).foregroundStyle(recording.color)
                Text(recording.text)
            }
            .font(.callout)
            Divider()
            HStack {
                Button("Open Metron") { open(.main) }
                Button("Timeline") { open(.timeline) }
                Spacer()
                Button("Settings…", systemImage: "gearshape") { open(.settings) }
                    .labelStyle(.iconOnly)
                    .help("Settings")
                Button("Quit Metron", systemImage: "power") { open(.quit) }
                    .labelStyle(.iconOnly)
                    .help("Quit Metron")
            }
            .controlSize(.small)
        }
        .padding(12)
        .frame(width: 290)
    }

    private func figures(_ s: Snapshot) -> some View {
        Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 6) {
            load("CPU", s.cpuTotalPct, TierStyle.total)
            ForEach(Array(s.tiers.enumerated()), id: \.offset) { i, tier in
                load(tier.name, tier.loadPct, TierStyle.color(i), at: tier.freqMhz)
            }
            if let power = s.power { figure("Chip power", Format.watts(power.chipW)) }
            if let c = s.temps?.cpuC { figure("CPU temperature", "\(Int(c.rounded())) °C") }
        }
    }

    /// Who is busy; a click opens the main window at it.
    @ViewBuilder private func apps(_ apps: [BusyApp]) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("Busiest apps").font(.caption).foregroundStyle(.secondary)
            ForEach(apps, id: \.rowId) { app in
                Button { open(.app(app)) } label: {
                    HStack(spacing: 6) {
                        Image(nsImage: ProcessIcons.icon(forPath: app.path)).resizable().frame(width: 14, height: 14)
                        Text(app.name).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 8)
                        Text(ProcessFormat.percent(app.cpuPct) + "%").monospacedDigit().foregroundStyle(.secondary)
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help("Show it in Metron. 100% is one busy core.")
            }
        }
        .font(.callout)
    }

    private func load(_ name: String, _ percent: Double, _ color: Color, at mhz: UInt32? = nil) -> some View {
        GridRow {
            Text(name)
            GeometryReader { geo in
                Capsule().fill(.quaternary)
                Capsule().fill(color).frame(width: geo.size.width * min(max(percent, 0), 100) / 100)
            }
            .frame(height: 5)
            Text(Format.percent(percent) + (mhz.map { " · \(Format.ghz($0))" } ?? ""))
                .monospacedDigit().fixedSize().gridColumnAlignment(.trailing)
        }
    }

    private func figure(_ name: String, _ value: String) -> some View {
        GridRow {
            Text(name).gridCellColumns(2)
            Text(value).monospacedDigit()
        }
    }

    @ViewBuilder private var events: some View {
        if recent.isEmpty {
            Text("No spikes or alerts").font(.callout).foregroundStyle(.secondary)
        } else {
            VStack(alignment: .leading, spacing: 3) {
                ForEach(Array(recent.enumerated()), id: \.offset) { _, event in
                    let kind: GraphMarker.Kind = event.kind == .alert ? .alert : .spike
                    Button { open(.event(event)) } label: {
                        HStack(spacing: 6) {
                            Image(systemName: kind == .alert ? "bell.fill" : "bolt.fill")
                                .foregroundStyle(kind.color)
                                .frame(width: 12)
                            Text(event.name).lineLimit(1).truncationMode(.middle)
                            Spacer(minLength: 8)
                            Text(event.time, format: .dateTime.hour().minute())
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .help("\(event.detail). Click to show it in the Timeline.")
                }
            }
            .font(.callout)
        }
    }

    private var recording: (text: String, symbol: String, color: Color) {
        if problem != nil { return ("Background recording needs attention", "exclamationmark.triangle.fill", .orange) }
        return recorder?.state == .recording
            ? ("Recording in the background", "record.circle", .red)
            : ("Not recording in the background", "circle.dashed", .secondary)
    }
}

/// Reports when the panel opens and closes. The panel's views stay alive in
/// between, so `onAppear` doesn't tell.
private struct PanelWatcher: NSViewRepresentable {
    let changed: @MainActor (NSWindow, _ isVisible: Bool) -> Void

    func makeNSView(context: Context) -> WatchingView {
        WatchingView(changed: changed)
    }

    func updateNSView(_ view: WatchingView, context: Context) {
        view.changed = changed
    }

    final class WatchingView: NSView {
        var changed: @MainActor (NSWindow, Bool) -> Void
        private var wasVisible = false

        init(changed: @escaping @MainActor (NSWindow, Bool) -> Void) {
            self.changed = changed
            super.init(frame: .zero)
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

        override func viewDidMoveToWindow() {
            NotificationCenter.default.removeObserver(self)
            guard let window else { return }
            NotificationCenter.default.addObserver(
                self, selector: #selector(check), name: NSWindow.didChangeOcclusionStateNotification, object: window
            )
            check()
        }

        @objc private func check() {
            guard let window, window.isVisible != wasVisible else { return }
            wasVisible = window.isVisible
            changed(window, wasVisible)
        }
    }
}
