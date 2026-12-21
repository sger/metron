import AppKit

/// The standard About panel, with what Metron never does. The README says the
/// same; change both.
enum AboutPanel {
    @MainActor static func show() {
        NSApp.activate()
        NSApp.orderFrontStandardAboutPanel(options: [.credits: credits])
    }

    static var credits: NSAttributedString {
        let centered = NSMutableParagraphStyle()
        centered.alignment = .center
        centered.paragraphSpacing = 6
        let style: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.labelColor,
            .paragraphStyle: centered,
        ]
        let text = NSMutableAttributedString(
            string: """
                Metron changes only what you click, never by itself. Quit always asks first.
                No sudo, no kernel extension, no telemetry, no network connections.
                It never keeps command lines or looks at what goes over the network.
                Background recording is off until you turn it on, and stays on this Mac.

                """,
            attributes: style
        )
        let link = style.merging([.link: URL(string: "https://github.com/sger/metron")!]) { $1 }
        text.append(NSAttributedString(string: "Source code on GitHub", attributes: link))
        return text
    }
}
