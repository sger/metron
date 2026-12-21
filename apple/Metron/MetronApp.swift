import AppKit
import MetronKit
import SwiftUI

@main
struct MetronApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var model = MetronModel()
    @State private var recorder = BackgroundRecorder()
    @State private var timeline = TimelineModel()
    @State private var notifier = Notifier.shared
    @AppStorage(MenuBarItem.key) private var showsMenuBarItem = false
    @Environment(\.openWindow) private var openWindow

    var body: some Scene {
        Window("Metron", id: "main") {
            ContentView(model: model, recordsInBackground: recorder.status?.state == .recording)
                .frame(minWidth: 900, minHeight: 640)
                .samples(model, for: .main)
                .opensTimeline(timeline)
                .modifier(WelcomeSheet(recorder: recorder))
                .task {
                    await recorder.refresh()
                    if recorder.problem != nil { model.reportStoppedRecorder() }
                }
        }
        .windowResizability(.contentMinSize)
        // Wide enough for the graph and every tile.
        .defaultSize(width: 1280, height: 800)
        .commands {
            CommandGroup(replacing: .appInfo) {
                Button("About Metron") { AboutPanel.show() }
            }
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") {
                    NSWorkspace.shared.open(URL(string: "https://github.com/sger/metron/releases")!)
                }
            }
            CommandGroup(after: .toolbar) {
                Toggle("Highlight New and Exited Processes", isOn: $model.highlightChanges)
                Toggle("Shade Busy Cells", isOn: $model.shadesCells)
                Toggle("Hold Order", isOn: $model.holdsOrder)
                Menu("Tiles") { TileToggles(model: model) }
            }
            CommandGroup(after: .textEditing) { FindButton() }
            CommandMenu("Process") { ProcessButtons(model: model) }
            CommandGroup(replacing: .help) {
                Button("Metron Help") {
                    NSWorkspace.shared.open(URL(string: "https://github.com/sger/metron#readme")!)
                }
                Button("What Metron Can Read Here") { openWindow(id: "sources") }
            }
        }

        Window("Insights", id: "insights") {
            InsightsView(model: model)
                .frame(minWidth: 560, minHeight: 300)
                .samples(model, for: .insights)
                .opensTimeline(timeline)
        }
        .defaultSize(width: 760, height: 460)
        // Window › Insights.
        .keyboardShortcut("i", modifiers: [.command, .shift])

        Window("Timeline", id: "timeline") {
            TimelineScreen(model: timeline, recorder: recorder)
                .frame(minWidth: 760, minHeight: 480)
                .background(WindowWatcher(question: .isSeen) { timeline.isHidden = !$1 })
                .onAppear { AppDelegate.showInDock() }
        }
        .defaultSize(width: 1040, height: 680)
        // Window › Timeline.
        .keyboardShortcut("t", modifiers: [.command, .shift])

        Window("What Metron Can Read Here", id: "sources") {
            SourcesView(model: model)
                .frame(minWidth: 520, minHeight: 360)
                .samples(model, for: .sources)
        }
        .defaultSize(width: 620, height: 600)
        // In the Help menu instead of the Window menu.
        .commandsRemoved()

        Settings {
            SettingsView(model: model, recorder: recorder)
                .onAppear { AppDelegate.showInDock() }
        }

        MenuBarExtra(isInserted: $showsMenuBarItem) {
            MenuBarPanel(model: model, recorder: recorder).opensTimeline(timeline)
        } label: {
            MenuBarLabel(model: model)
        }
        .menuBarExtraStyle(.window)
        .onChange(of: showsMenuBarItem, initial: true) { _, isOn in
            model.menuBar = isOn
            // Dragged out of the menu bar while no window was open: nothing
            // would be left to click.
            if !isOn, NSApp.activationPolicy() == .accessory, !AppDelegate.hasWindows { NSApp.terminate(nil) }
        }
        .onChange(of: delegate.opensMainWindow, initial: true) { _, opens in
            // Only brings it to the front when it is open already.
            if opens { openWindow(id: "main") }
        }
        .onChange(of: notifier.clicked, initial: true) { _, alert in
            guard let alert else { return }
            notifier.clicked = nil
            Task { await open(alert) }
        }
    }

    /// A click on an alert's notification: its moment, if that was recorded.
    private func open(_ alert: MetronEvent) async {
        await recorder.refresh()
        AppDelegate.showInDock()
        if recorder.status?.state == .recording {
            openWindow(id: "timeline")
            await timeline.show(.moment(alert.time, about: alert.processNames))
        } else {
            openWindow(id: "main")
        }
        NSApp.activate()
    }
}

/// Edit › Find.
private struct FindButton: View {
    @FocusedValue(\.searchField) private var searchField

    var body: some View {
        Button("Find") { searchField?.wrappedValue = true }
            .keyboardShortcut("f")
            .disabled(searchField == nil)
    }
}

/// View › Tiles.
private struct TileToggles: View {
    let model: MetronModel

    var body: some View {
        ForEach(TileKind.allCases.filter { $0 != .battery || model.hasBattery }, id: \.self) { kind in
            Toggle(kind.title, isOn: Binding(
                get: { !model.hiddenTiles.contains(kind) },
                set: { if $0 { model.hiddenTiles.remove(kind) } else { model.hiddenTiles.insert(kind) } }
            ))
        }
    }
}

/// For the selected process or app. Quitting asks first.
private struct ProcessButtons: View {
    let model: MetronModel

    var body: some View {
        PauseButtons(model: model)
        Button("Resume All Paused") { model.resumeAll() }
            .disabled(model.paused.isEmpty)
        Divider()
        Group {
            Button("Quit Process…") { quit(force: false) }
                .keyboardShortcut("q", modifiers: [.command, .option])
            Button("Force Quit Process…") { quit(force: true) }
        }
        .disabled(model.selectedPid == nil || model.inspectedExited)
    }

    private func quit(force: Bool) {
        if let pid = model.selectedPid { model.quit(pid, force: force) }
    }
}

extension View {
    /// Keeps the figures coming while this window is open, and every second
    /// while it can be seen.
    fileprivate func samples(_ model: MetronModel, for window: MetronModel.LiveWindow) -> some View {
        onAppear {
            AppDelegate.showInDock()
            model.opened(window)
        }
        .onDisappear { model.closed(window) }
        .background(WindowWatcher(question: .isSeen) { model.seen(window, $1) })
    }
}
