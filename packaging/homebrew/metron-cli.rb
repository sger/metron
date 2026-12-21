class MetronCli < Formula
  desc "Read-only top, recorder and metrics for Apple Silicon"
  homepage "https://github.com/sger/metron"
  url "https://github.com/sger/metron.git",
      tag:      "v@VERSION@",
      revision: "@REVISION@"
  license "MIT"

  depends_on "rust" => :build
  depends_on arch: :arm64
  depends_on macos: :sequoia

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/metron-cli")
  end

  def caveats
    <<~EOS
      Background recording is off until you turn it on:
        metron agent install
      Run that again after an upgrade, so the recorder uses the new version.
      Before you uninstall metron-cli, turn it off:
        metron agent uninstall
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/metron --version")
    assert_match "loopback", shell_output("#{bin}/metron serve --listen 192.0.2.1:9470 2>&1", 1)
  end
end
