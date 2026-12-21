import MetronKit
import SwiftUI

/// The first launch: what Metron is, and the two things that go on when its
/// window is closed. Both are off until the user turns them on.
struct WelcomeSheet: ViewModifier {
    let recorder: BackgroundRecorder
    @AppStorage("welcomed") private var welcomed = false
    @AppStorage(MenuBarItem.key) private var showsMenuBarItem = false
    @State private var isShown = false

    func body(content: Content) -> some View {
        content
            .task {
                guard !welcomed, !HistoryFolder.isElsewhere else { return }
                await recorder.refresh()
                // Whoever turned the recorder on has made the choice already.
                if recorder.status?.installed == true { welcomed = true } else { isShown = true }
            }
            .sheet(isPresented: $isShown) {
                WelcomeView(
                    location: recorder.location, isBusy: recorder.isBusy,
                    failure: recorder.failure, showsMenuBarItem: showsMenuBarItem, notNow: close, go: go
                )
            }
    }

    private func go(records: Bool, menuBar: Bool) {
        showsMenuBarItem = menuBar
        guard records else { return close() }
        Task {
            await recorder.turnOn()
            // Otherwise the sheet stays and says why.
            if recorder.failure == nil { close() }
        }
    }

    private func close() {
        // On the disk image it can't record, so it asks again in Applications.
        if recorder.location == .permanent { welcomed = true }
        isShown = false
    }
}

struct WelcomeView: View {
    let location: AppLocation
    var isBusy = false
    var failure: String?
    @State var records = false
    @State var showsMenuBarItem = false
    var notNow: () -> Void = {}
    var go: (_ records: Bool, _ menuBar: Bool) -> Void = { _, _ in }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                Text("Welcome to Metron").font(.title.weight(.semibold))
                Text("See what every process does and which cores it runs on. Metron changes only what you click, never by itself. Quit always asks first.")
                    .fixedSize(horizontal: false, vertical: true)
                Text("Two things can go on while its window is closed. Both are off until you turn them on.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding([.horizontal, .top], 24)
            Form {
                Toggle(isOn: $records) {
                    Text("Record in the background")
                    Text("Look up later what your Mac was doing. Every 2 seconds it notes the load, power and busiest processes. It keeps the last 7 days, up to 500 MB, and everything stays on this Mac.")
                }
                .disabled(location == .temporary)
                if location == .temporary {
                    note("Move Metron to Applications to turn this on.")
                }
                Toggle(isOn: $showsMenuBarItem) {
                    Text("Show Metron in the menu bar")
                    Text("The CPU load at a glance, and alerts while no window is open.")
                }
                if let failure { note(failure) }
            }
            .formStyle(.grouped)
            .scrollDisabled(true)
            .fixedSize(horizontal: false, vertical: true)
            .disabled(isBusy)
            HStack {
                Text("You can change both in Settings.").font(.callout).foregroundStyle(.secondary)
                Spacer()
                if isBusy { ProgressView().controlSize(.small) }
                Button("Not Now", action: notNow).keyboardShortcut(.cancelAction)
                Button("Continue") { go(records, showsMenuBarItem) }.keyboardShortcut(.defaultAction)
            }
            .disabled(isBusy)
            .padding([.horizontal, .bottom], 24)
            .padding(.top, 4)
        }
        .frame(width: 520)
    }

    private func note(_ text: String) -> some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        }
    }
}
