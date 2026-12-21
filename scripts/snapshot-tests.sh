#!/usr/bin/env bash
# Compare Metron's screens with the saved pictures in
# apple/MetronSnapshotTests/__Snapshots__.
#
# Usage: scripts/snapshot-tests.sh            compare
#        scripts/snapshot-tests.sh --record   replace the saved pictures, then
#                                             compare once to prove they repeat
#
# After a failure, build/snapshot-failures holds each reference, the new
# picture and the difference.
#
# Fonts and controls change between macOS versions, so the pictures only
# count on the version in __Snapshots__/recorded-on.txt; elsewhere the tests
# are skipped. After a macOS update, record again from a clean checkout.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SNAPSHOTS="$ROOT/apple/MetronSnapshotTests/__Snapshots__"
FAILURES="$ROOT/build/snapshot-failures"
RESULT="$ROOT/build/snapshot-tests.xcresult"
THIS_MACOS="$(sw_vers -productVersion)"

RECORD=0
case "${1:-}" in
    "") ;;
    --record) RECORD=1 ;;
    *) echo "usage: $0 [--record]" >&2; exit 2 ;;
esac

if [[ -z "${DEVELOPER_DIR:-}" ]] && [[ "$(xcode-select -p 2>/dev/null)" == *CommandLineTools* ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

"$ROOT/scripts/build-xcframework.sh"
(cd "$ROOT/apple" && xcodegen --quiet --spec snapshot-tests.yml)

xcode() {
    xcodebuild "$@" \
        -project "$ROOT/apple/MetronSnapshotTests.xcodeproj" \
        -scheme MetronSnapshotTests \
        -destination 'platform=macOS,arch=arm64' \
        -derivedDataPath "$ROOT/build/snapshot-dd" \
        -quiet
}

echo "==> building"
mkdir -p "$ROOT/build"
if ! xcode build-for-testing >"$ROOT/build/snapshot-build.log" 2>&1; then
    grep -E "(error|warning): " "$ROOT/build/snapshot-build.log" | grep -v "^ *|" | sort -u >&2
    echo "==> build failed; see $ROOT/build/snapshot-build.log" >&2
    exit 1
fi

# run_tests <record mode>: xcodebuild passes TEST_RUNNER_* on to the tests.
run_tests() {
    rm -rf "$RESULT"
    TEST_RUNNER_SNAPSHOT_TESTING_RECORD="$1" xcode test-without-building -resultBundlePath "$RESULT"
}

if [[ $RECORD == 1 ]]; then
    mkdir -p "$SNAPSHOTS"
    find "$SNAPSHOTS" -name '*.png' -delete
    echo "$THIS_MACOS" >"$SNAPSHOTS/recorded-on.txt"
    echo "==> recording on macOS $THIS_MACOS"
    # The library reports every recorded picture as a failure.
    run_tests all >"$ROOT/build/snapshot-record.log" 2>&1 || true
    echo "==> $(find "$SNAPSHOTS" -name '*.png' | wc -l | tr -d ' ') pictures, $(du -sh "$SNAPSHOTS" | cut -f1)"
fi

RECORDED_ON="$(cat "$SNAPSHOTS/recorded-on.txt" 2>/dev/null || echo "nothing yet")"
if [[ "$RECORDED_ON" != "$THIS_MACOS" ]]; then
    echo "==> SKIPPED: the pictures are from macOS $RECORDED_ON, this is $THIS_MACOS"
    exit 0
fi

echo "==> comparing with the saved pictures"
rm -rf "$FAILURES"
if run_tests never; then
    echo "==> all screens match"
else
    mkdir -p "$FAILURES"
    xcrun xcresulttool export attachments --path "$RESULT" --output-path "$FAILURES" >/dev/null || true
    echo "==> screens differ; see $FAILURES" >&2
    exit 1
fi
