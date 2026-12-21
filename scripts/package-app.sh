#!/usr/bin/env bash
# Builds Metron.app (Release), signs it ad hoc with the hardened runtime and
# wraps it in a DMG:
#
#   scripts/package-app.sh
#
# Metron is open source and deliberately not notarized: macOS asks users to
# approve it once on first launch (see the README).
#
# Writes dist/Metron-<version>.dmg, its .sha256 and dist/release-notes.md
# (from CHANGELOG.md).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

case "${1:-}" in
    "") ;;
    -h|--help) sed -n '2,11p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
esac

# xcodebuild needs full Xcode, not the Command Line Tools.
if [[ -z "${DEVELOPER_DIR:-}" ]] && [[ "$(xcode-select -p 2>/dev/null)" == *CommandLineTools* ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

cd "$ROOT"

# One version for the crates and the app.
VERSION="$(awk '/^\[workspace.package\]/{p=1} p && /^version *=/{gsub(/[" ]/,""); split($0,a,"="); print a[2]; exit}' Cargo.toml)"
APP_VERSION="$(awk -F'"' '/MARKETING_VERSION:/{print $2; exit}' apple/project.yml)"
if [[ -z "$VERSION" || "$VERSION" != "$APP_VERSION" ]]; then
    echo "error: Cargo.toml version ($VERSION) and MARKETING_VERSION in apple/project.yml ($APP_VERSION) differ" >&2
    exit 1
fi
if ! grep -q "^## $VERSION " CHANGELOG.md; then
    echo "error: CHANGELOG.md has no '## $VERSION' entry" >&2
    exit 1
fi
if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
    echo "warning: the working tree has uncommitted changes; this build won't match a commit" >&2
fi

BUILD="$ROOT/build/package"
DIST="$ROOT/dist"
APP="$BUILD/Metron.app"
DMG="$DIST/Metron-$VERSION.dmg"

echo "==> Metron $VERSION"
scripts/build-xcframework.sh
(cd apple && xcodegen -q)

echo "==> xcodebuild (Release)"
rm -rf "$BUILD"
mkdir -p "$BUILD" "$DIST"
xcodebuild -project apple/Metron.xcodeproj -scheme Metron -configuration Release \
    -destination 'generic/platform=macOS' -derivedDataPath "$ROOT/build/DerivedData" build -quiet
ditto "$ROOT/build/DerivedData/Build/Products/Release/Metron.app" "$APP"

echo "==> codesign (ad hoc, hardened runtime)"
# From the inside out: the app's signature covers the bundled command's.
CLI="$APP/Contents/Helpers/metron"
codesign --force --options runtime --identifier com.spirosgerokostas.metron.cli --sign - "$CLI"
codesign --force --options runtime --sign - "$APP"
codesign --verify --deep --strict --verbose=1 "$APP"
for signed in "$APP" "$CLI"; do
    SIGNATURE="$(codesign --display --verbose=2 "$signed" 2>&1)"
    if [[ "$SIGNATURE" != *"flags="*"runtime"* ]]; then
        echo "error: $signed isn't signed with the hardened runtime" >&2
        exit 1
    fi
done
if [[ "$("$CLI" --version)" != "metron $VERSION" ]]; then
    echo "error: the bundled command is $("$CLI" --version), not $VERSION" >&2
    exit 1
fi

echo "==> DMG"
STAGE="$BUILD/dmg"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/Metron.app"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "Metron $VERSION" -srcfolder "$STAGE" -fs HFS+ -format UDZO "$DMG"
hdiutil verify -quiet "$DMG"

(cd "$DIST" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")

# Release notes: this version's CHANGELOG entry plus install steps.
{
    awk -v v="$VERSION" '$0 ~ "^## "v" " {p=1; next} p && /^## / {exit} p' CHANGELOG.md |
        sed "s|](docs/|](https://github.com/sger/metron/blob/v$VERSION/docs/|g" # a release page has no relative links
    echo
    echo "### Install"
    echo
    echo "\`brew install --cask sger/metron/metron\`, or download \`Metron-$VERSION.dmg\` and drag Metron to Applications."
    echo "Metron is open source and not notarized, so the first launch needs one approval:"
    echo "open it once, then choose **Open Anyway** in System Settings › Privacy & Security."
    echo "Or clear the quarantine flag: \`xattr -dr com.apple.quarantine /Applications/Metron.app\`."
    echo "You can also build it from source: see the README."
    echo
    echo "The command line tool: \`brew install sger/metron/metron-cli\`, or"
    echo "\`cargo install --git https://github.com/sger/metron metron-cli\`."
    echo
    echo "SHA-256: \`$(cut -d' ' -f1 "$DMG.sha256")\`"
} > "$DIST/release-notes.md"

echo "==> Gatekeeper (for information)"
spctl --assess --type execute --verbose=2 "$APP" 2>&1 || true

echo "==> done"
ls -lh "$DMG" "$DMG.sha256" "$DIST/release-notes.md"
