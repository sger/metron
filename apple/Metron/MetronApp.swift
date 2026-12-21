import AppKit
import SwiftUI

@main
struct MetronApp: App {
    @State private var model = MetronModel()
    @State private var recorder = BackgroundRecorder()
    @State private var timeline = TimelineModel()

    var body: some Scene {
        Window("Metron", id: "main") {
            ContentView(model: model)
                .frame(minWidth: 900, minHeight: 640)
                // Runs the sampling loop; cancelled when the window closes.
                .task { await model.run() }
                .task {
                    await recorder.refresh()
                    if recorder.problem != nil { model.reportStoppedRecorder() }
                }
        }
        .windowResizability(.contentMinSize)
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") {
                    NSWorkspace.shared.open(URL(string: "https://github.com/sger/metron/releases")!)
                }
            }
            CommandGroup(after: .toolbar) {
                Toggle("Highlight New and Exited Processes", isOn: $model.highlightChanges)
            }
        }

        Window("Insights", id: "insights") {
            InsightsView(model: model)
                .frame(minWidth: 560, minHeight: 300)
        }
        .defaultSize(width: 760, height: 460)
        // Window › Insights.
        .keyboardShortcut("i", modifiers: [.command, .shift])

        Window("Timeline", id: "timeline") {
            TimelineScreen(model: timeline)
                .frame(minWidth: 760, minHeight: 480)
        }
        .defaultSize(width: 1040, height: 680)
        // Window › Timeline.
        .keyboardShortcut("t", modifiers: [.command, .shift])

        Settings {
            SettingsView(model: model, recorder: recorder)
        }
    }
}

