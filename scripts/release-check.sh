#!/usr/bin/env bash
# Whether a tag can be published. GitHub asks this before it builds a release,
# and scripts/release.sh before it makes the tag.
#
# Usage: scripts/release-check.sh v0.4.0 [--before-push]
#
# The versions and the changelog have to fit, the commit has to be on main,
# and nothing may have been published under this version. --before-push leaves
# out the check for main, which the commit hasn't reached yet.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
TAG="${1:?usage: scripts/release-check.sh v<version> [--before-push]}"
VERSION="${TAG#v}"
FAILED=0

complain() {
    echo "error: $1" >&2
    FAILED=1
}

if [[ ! "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "error: \"$TAG\" isn't a version tag such as v0.4.0" >&2
    exit 1
fi

for file in Cargo.toml app/Cargo.toml; do
    found="$(sed -n 's/^version = "\(.*\)"/\1/p' "$file" | head -1)"
    [[ "$found" == "$VERSION" ]] || complain "$file says $found, not $VERSION"
done

entry="$(grep -m1 "^## $VERSION " CHANGELOG.md || true)"
if [[ -z "$entry" ]]; then
    complain "CHANGELOG.md has no entry for $VERSION"
elif [[ ! "$entry" =~ [0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then
    complain "the changelog entry has no date: $entry"
fi

if [[ "${2:-}" != "--before-push" ]]; then
    git merge-base --is-ancestor HEAD origin/main || complain "this commit isn't on main"
fi

# Only "not found" means that there is none.
if answer="$(gh release view "$TAG" --json tagName 2>&1)"; then
    complain "$TAG is already published"
elif [[ "$answer" != *"release not found"* ]]; then
    complain "GitHub doesn't say whether $TAG is published: $answer"
fi

[[ "$FAILED" == 0 ]] || exit 1
echo "$TAG can be released."
