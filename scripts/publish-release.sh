#!/bin/sh

# Tag HEAD and publish its GitHub release. Run by .github/workflows/release.yml.
#
# Usage: scripts/publish-release.sh <commit message>
#   The message's subject is "chore(release): v1.2.3", with or without the
#   " (#123)" that squash merging adds. Needs gh.

set -eu
cd "$(dirname "$0")/.."

fail() { echo "$1" >&2; exit 1; }

subject=$(printf '%s\n' "${1:-}" | head -n 1)
tag=$(printf '%s\n' "$subject" |
    sed -nE 's/^chore\(release\): (v[0-9]+\.[0-9]+\.[0-9]+)( \(#[0-9]+\))?$/\1/p')
[ -n "$tag" ] || fail "Not a release commit: $subject"
grep -qx "version = \"${tag#v}\"" Cargo.toml || fail "Cargo.toml does not have version ${tag#v}"

if gh release view "$tag" >/dev/null 2>&1; then
    echo "$tag is already published"
    exit 0
fi

# The lines between this version's heading, "## 1.2.3 (2026-01-31)", and the next one.
notes=$(awk -v version="${tag#v}" '/^## / { found = ($2 == version); next } found' CHANGELOG.md)
[ -n "$notes" ] || fail "CHANGELOG.md has no section for ${tag#v}"

printf '%s\n' "$notes" | gh release create "$tag" --target "$(git rev-parse HEAD)" --title "$tag" --notes-file -
