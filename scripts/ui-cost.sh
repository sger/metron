#!/usr/bin/env bash
# What one tick costs Metron's main window, in millions of instructions, with
# made-up but busy data that is the same every time. At one tick a second,
# 100 M is about 1 % of a core. Compare a change with the commit before it.
#
# Shows a window for a few seconds; it doesn't take the focus. Don't cover it:
# macOS doesn't draw what nobody can see.
#
# Usage: scripts/ui-cost.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ -z "${DEVELOPER_DIR:-}" ]] && [[ "$(xcode-select -p 2>/dev/null)" == *CommandLineTools* ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

"$ROOT/scripts/build-xcframework.sh" >/dev/null
(cd "$ROOT/apple" && xcodegen --quiet --spec snapshot-tests.yml)
LOG="$ROOT/build/ui-cost.log"
if ! TEST_RUNNER_UI_COST=1 xcodebuild test \
    -project "$ROOT/apple/MetronSnapshotTests.xcodeproj" -scheme MetronSnapshotTests \
    -configuration Release ENABLE_TESTABILITY=YES \
    -destination 'platform=macOS,arch=arm64' -derivedDataPath "$ROOT/build/snapshot-dd" \
    -only-testing:MetronSnapshotTests/CostTests >"$LOG" 2>&1; then
    grep -E "(error|warning): " "$LOG" | sort -u >&2 || true
    echo "==> failed; see $LOG" >&2
    exit 1
fi
grep -o "UI-COST.*" "$LOG" | sort -u | cut -c9-
