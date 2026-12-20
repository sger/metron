import SwiftUI

@main
struct MetronApp: App {
    @State private var model = MetronModel()

    var body: some Scene {
        Window("Metron", id: "main") {
            ContentView(model: model)
                .frame(minWidth: 900, minHeight: 640)
                // Runs the sampling loop; cancelled when the window closes.
                .task { await model.run() }
        }
        .windowResizability(.contentMinSize)
    }
}
