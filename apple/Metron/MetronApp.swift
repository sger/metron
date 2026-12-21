import AppKit
import SwiftUI

@main
struct MetronApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var model = MetronModel()
    @State private var recorder = BackgroundRecorder()
    @State private var timeline = TimelineModel()
    @AppStorage(MenuBarItem.key) private var showsMenuBarItem = false

    var body: some Scene {
        Window("Metron", id: "main") {
            ContentView(model: model)
                .frame(minWidth: 900, minHeight: 640)
                .samples(model, for: .main)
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
                Toggle("Hold Order", isOn: $model.holdsOrder)
            }
            CommandGroup(after: .textEditing) { FindButton() }
            CommandMenu("Process") { QuitButtons(model: model) }
        }

        Window("Insights", id: "insights") {
            InsightsView(model: model)
                .frame(minWidth: 560, minHeight: 300)
                .samples(model, for: .insights)
        }
        .defaultSize(width: 760, height: 460)
        // Window › Insights.
        .keyboardShortcut("i", modifiers: [.command, .shift])

        Window("Timeline", id: "timeline") {
            TimelineScreen(model: timeline)
                .frame(minWidth: 760, minHeight: 480)
                .onAppear { AppDelegate.showInDock() }
        }
        .defaultSize(width: 1040, height: 680)
        // Window › Timeline.
        .keyboardShortcut("t", modifiers: [.command, .shift])

        Settings {
            SettingsView(model: model, recorder: recorder)
                .onAppear { AppDelegate.showInDock() }
        }

        MenuBarExtra(isInserted: $showsMenuBarItem) {
            MenuBarPanel(model: model, recorder: recorder)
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

/// For the selected process or app. Both ask first.
private struct QuitButtons: View {
    let model: MetronModel

    var body: some View {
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
    /// Keeps the figures coming while this window is open.
    fileprivate func samples(_ model: MetronModel, for window: MetronModel.LiveWindow) -> some View {
        onAppear {
            AppDelegate.showInDock()
            model.opened(window)
        }
        .onDisappear { model.closed(window) }
    }
}
