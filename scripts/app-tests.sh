#!/usr/bin/env bash
# Tests of the GPUI app (app/). Everything is drawn and clicked in memory: no
# window opens, and the pointer and the focus stay where they are.
#
# Usage: scripts/app-tests.sh [name…]            the tests, then the pictures
#        scripts/app-tests.sh --record [name…]   replace the saved pictures
#
# Names choose pictures that contain one of the words. A picture that differs
# is left in app/target/pictures; the saved ones are in app/tests/pictures.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../app"
rm -rf target/pictures
if [[ $# == 0 ]]; then
    cargo test --quiet --locked --lib
fi
cargo test --quiet --locked --test pictures -- "$@"
