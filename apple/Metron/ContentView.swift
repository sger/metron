import MetronKit
import SwiftUI

struct ContentView: View {
    let model: MetronModel

    var body: some View {
        VStack(spacing: 0) {
            Group {
                if let snapshot = model.snapshot {
                    CoreGridView(snapshot: snapshot)
                } else if let error = model.error {
                    ContentUnavailableView(
                        "Sampler failed",
                        systemImage: "exclamationmark.triangle",
                        description: Text(error)
                    )
                } else {
                    ProgressView("Sampling…")
                        .frame(maxWidth: .infinity, minHeight: 220)
                }
            }
            .padding()

            Divider()

            ContentUnavailableView(
                "Process grid",
                systemImage: "list.bullet.rectangle",
                description: Text("Arrives in milestone 4.")
            )
            .frame(maxHeight: .infinity)

            Divider()

            StatusBarView(snapshot: model.snapshot, error: model.error)
        }
        .navigationSubtitle(model.snapshot?.chip ?? "")
    }
}
