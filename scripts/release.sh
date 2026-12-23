#!/usr/bin/env bash
# Releases a version. GitHub does the rest: it tests the tag again, builds the
# DMG and publishes it at once.
#
# Usage: scripts/release.sh 0.4.0             on an up-to-date main
#        scripts/release.sh 0.4.0 --dry-run   on any branch; nothing stays changed
#
# Sets the version and the date in the changelog, runs all tests with the
# pictures, which only a real Mac can check, and shows what will be committed.
# Nothing is committed or pushed before you have typed the version.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
VERSION="${1:?usage: scripts/release.sh <version> [--dry-run]}"
TAG="v$VERSION"
FILES=(Cargo.toml Cargo.lock app/Cargo.toml app/Cargo.lock CHANGELOG.md)
DRY_RUN=""
case "${2:-}" in
    "") ;;
    --dry-run) DRY_RUN=yes ;;
    *) echo "unknown option: $2" >&2; exit 2 ;;
esac

stop() {
    echo "error: $1" >&2
    exit 1
}

[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "\"$VERSION\" isn't a version such as 0.4.0"
[[ -z "$(git status --porcelain)" ]] || stop "there are uncommitted changes"
grep -q "^## $VERSION " CHANGELOG.md || stop "CHANGELOG.md has no entry for $VERSION"
git fetch --quiet origin main
if [[ -z "$DRY_RUN" ]]; then
    [[ "$(git branch --show-current)" == main ]] || stop "this isn't the branch main"
    [[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || stop "main isn't the same as on GitHub"
fi
[[ -z "$(git tag --list "$TAG")" ]] || stop "the tag $TAG exists here"
[[ -z "$(git ls-remote --tags origin "refs/tags/$TAG")" ]] || stop "the tag $TAG exists on GitHub"

# Until the commit, every way out puts the files back.
trap 'git restore --staged --worktree -- "${FILES[@]}"' EXIT

echo "==> version and date"
sed -i '' "s/^version = \".*\"/version = \"$VERSION\"/
    s/\(path = \"crates\/[^\"]*\", version = \)\"[^\"]*\"/\1\"$VERSION\"/" Cargo.toml
sed -i '' "s/^version = \".*\"/version = \"$VERSION\"/" app/Cargo.toml
sed -i '' "s/^## $VERSION .*/## $VERSION — $(date +%Y-%m-%d)/" CHANGELOG.md
cargo update --quiet --offline --workspace
cargo update --quiet --offline --workspace --manifest-path app/Cargo.toml
scripts/release-check.sh "$TAG" --before-push

echo "==> tests"
cargo fmt --check
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo test --quiet --locked
(cd app && cargo fmt --check && cargo clippy --quiet --locked --all-targets -- -D warnings)
PICTURES="$(mktemp)"
scripts/app-tests.sh 2>&1 | tee "$PICTURES"
if grep -q "^SKIPPED" "$PICTURES"; then
    stop "the pictures weren't checked: record them on this macOS first (docs/development.md)"
fi

echo "==> what will be committed"
git --no-pager diff --stat
git --no-pager diff --unified=0 -- Cargo.toml app/Cargo.toml CHANGELOG.md

if [[ -n "$DRY_RUN" ]]; then
    echo "==> dry run: everything passed, and the files are as before"
    exit 0
fi

echo
echo "This commits \"Metron $VERSION\", pushes main and the tag $TAG, and GitHub"
echo "publishes the release as soon as its tests have passed."
read -r -p "Type the version to go on: " answer || true
[[ "$answer" == "$VERSION" ]] || stop "stopped, nothing was changed"

git commit --quiet --message "Metron $VERSION" -- "${FILES[@]}"
trap - EXIT
git tag --annotate "$TAG" --message "Metron $VERSION"
git push --atomic origin main "$TAG" ||
    stop "the commit and the tag are only here. Try again: git push --atomic origin main $TAG"
echo "==> pushed. To follow it: gh run watch"
