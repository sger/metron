cask "metron" do
  version "@VERSION@"
  sha256 "@SHA256@"

  url "https://github.com/sger/metron/releases/download/v#{version}/Metron-#{version}.dmg"
  name "Metron"
  desc "Read-only process and core inspector"
  homepage "https://github.com/sger/metron"

  depends_on arch: :arm64
  depends_on macos: :sequoia

  app "Metron.app"

  # Homebrew runs this for upgrades too, so it must not stop the background
  # recorder: an upgrade would silently turn it off.
  uninstall quit: "com.spirosgerokostas.metron"

  zap launchctl: "com.spirosgerokostas.metron.agent",
      trash:     [
        "~/Library/Application Support/Metron",
        "~/Library/LaunchAgents/com.spirosgerokostas.metron.agent.plist",
        "~/Library/Preferences/com.spirosgerokostas.metron.plist",
      ]

  caveats <<~EOS
    Metron is open source and not notarized, so macOS asks you to approve it once:
      1. Open Metron, and dismiss the warning.
      2. In System Settings > Privacy & Security, choose "Open Anyway".
    An upgrade may need approving again.

    Before you uninstall Metron, turn off Settings > Recording if you use it.
  EOS
end
