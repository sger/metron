#!/usr/bin/env bash
# Fills in the Homebrew formula and cask for a release:
#
#   scripts/homebrew.sh
#
# Run it after scripts/package-app.sh and after tagging v<version>. It writes
# dist/homebrew/Formula/metron-cli.rb and dist/homebrew/Casks/metron.rb; copy
# both folders into the tap, github.com/sger/homebrew-metron.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

case "${1:-}" in
    "") ;;
    -h|--help) sed -n '2,8p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
esac

VERSION="$(awk '/^\[workspace.package\]/{p=1} p && /^version *=/{gsub(/[" ]/,""); split($0,a,"="); print a[2]; exit}' Cargo.toml)"
DMG="dist/Metron-$VERSION.dmg"

if ! REVISION="$(git rev-parse --verify --quiet "v$VERSION^{commit}")"; then
    echo "error: there is no tag v$VERSION yet" >&2
    exit 1
fi
if [[ ! -f "$DMG" ]]; then
    echo "error: $DMG is missing; run scripts/package-app.sh" >&2
    exit 1
fi
# From the file itself, not from the .sha256 next to it.
SHA256="$(shasum -a 256 "$DMG" | cut -d' ' -f1)"

fill() {
    mkdir -p "$(dirname "$2")"
    sed -e "s/@VERSION@/$VERSION/" -e "s/@REVISION@/$REVISION/" -e "s/@SHA256@/$SHA256/" "$1" > "$2"
    if grep -n '@[A-Z0-9]*@' "$2"; then
        echo "error: $2 still has a placeholder" >&2
        exit 1
    fi
}
fill packaging/homebrew/metron-cli.rb dist/homebrew/Formula/metron-cli.rb
fill packaging/homebrew/metron.rb dist/homebrew/Casks/metron.rb

echo "==> Metron $VERSION, commit $REVISION"
echo "==> DMG $SHA256"
echo "==> dist/homebrew is ready for the tap. The cask's checksum only matches"
echo "    this DMG: attach this one to the release."
