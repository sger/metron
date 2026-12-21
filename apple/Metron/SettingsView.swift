import MetronKit
import SwiftUI

enum SettingsTab: String {
    /// Saved, so that a button elsewhere can choose the tab to open.
    static let key = "settingsTab"
    case general, alerts, recording
}

struct SettingsView: View {
    @Bindable var model: MetronModel
    let recorder: BackgroundRecorder
    @AppStorage(SettingsTab.key) private var tab = SettingsTab.general

    var body: some View {
        TabView(selection: $tab) {
            GeneralSettings()
                .tabItem { Label("General", systemImage: "gearshape") }
                .tag(SettingsTab.general)
            AlertsSettings(rules: $model.alertRules)
                .tabItem { Label("Alerts", systemImage: "bell") }
                .tag(SettingsTab.alerts)
            RecordingSettings(recorder: recorder)
                .tabItem { Label("Recording", systemImage: "record.circle") }
                .tag(SettingsTab.recording)
        }
        .frame(width: 620, height: 360)
    }
}

struct GeneralSettings: View {
    @AppStorage(MenuBarItem.key) private var showsMenuBarItem = false

    var body: some View {
        Form {
            Toggle(isOn: $showsMenuBarItem) {
                Text("Show Metron in the menu bar")
                Text("Shows the CPU load, and turns orange after a spike and red after an alert. Metron then keeps running when you close its windows, without a Dock icon, and alert notifications still arrive.")
            }
        }
        .formStyle(.grouped)
    }
}

/// CPU alerts: when processes matching a name use more than a threshold
/// for a while, Metron logs an event, marks the graph and, if asked, posts
/// a notification. Alerts only watch; they never act on a process.
struct AlertsSettings: View {
    @Binding var rules: [AlertRule]
    @State private var selection: AlertRule.ID?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Alert when processes with a matching name use at least this much CPU, summed, for the hold time. `*` matches anything, so `cargo*` covers cargo-clippy too. CPU is % of one core: 200% is two busy cores. Alerts only watch: they never act on a process.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Table($rules, selection: $selection) {
                TableColumn("On") { $rule in
                    Toggle("On", isOn: $rule.enabled).labelsHidden()
                }
                .width(28)
                TableColumn("Process name") { $rule in
                    TextField("Name", text: $rule.nameMatch, prompt: Text("cargo*"))
                }
                TableColumn("CPU %") { $rule in
                    TextField("CPU %", value: $rule.thresholdPct, format: .number.precision(.fractionLength(0)))
                        .multilineTextAlignment(.trailing)
                }
                .width(60)
                TableColumn("Hold (s)") { $rule in
                    TextField("Seconds", value: $rule.holdSeconds, format: .number.precision(.fractionLength(0)))
                        .multilineTextAlignment(.trailing)
                }
                .width(60)
                TableColumn("Notify") { $rule in
                    Toggle("Notify", isOn: $rule.notify).labelsHidden()
                        .help("Also post a macOS notification")
                }
                .width(44)
            }
            HStack(spacing: 0) {
                Button {
                    let rule = AlertRule(nameMatch: "", thresholdPct: 100, holdSeconds: 10)
                    rules.append(rule)
                    selection = rule.id
                } label: {
                    Image(systemName: "plus").frame(width: 20, height: 16)
                }
                .help("Add an alert")
                Button {
                    rules.removeAll { $0.id == selection }
                    selection = nil
                } label: {
                    Image(systemName: "minus").frame(width: 20, height: 16)
                }
                .disabled(selection == nil)
                .help("Remove the selected alert")
            }
            .buttonStyle(.bordered)
        }
        .padding()
    }
}
