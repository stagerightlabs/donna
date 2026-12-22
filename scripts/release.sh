#!/bin/sh

# Release Donna: bump the version, update CHANGELOG.md, commit and tag.
# Pushes nothing. Needs git-cliff.
#
# Usage: scripts/release.sh [version]
#   With no version, the commits since the last tag decide it.

set -eu
cd "$(dirname "$0")/.."

fail() { echo "$1" >&2; exit 1; }

command -v git-cliff >/dev/null || fail "git-cliff is required: cargo install git-cliff --locked"
[ "$(git branch --show-current)" = main ] || fail "Switch to main first"
[ -z "$(git status --porcelain)" ] || fail "Commit or stash your changes first"
git fetch --quiet --tags origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || fail "main does not match origin/main"

tag=v${1:-$(git cliff --bumped-version | sed 's/^v//')}
echo "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || fail "Not a version: ${tag#v}"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || fail "$tag already exists: nothing to release"

sed -i "s/^version = .*/version = \"${tag#v}\"/" Cargo.toml
cargo update --quiet --workspace --offline
git cliff --tag "$tag" --output CHANGELOG.md

git add Cargo.toml Cargo.lock CHANGELOG.md
git commit --quiet -m "chore(release): $tag"
git tag -a "$tag" -m "$tag"

git show --stat --format='%h %s' HEAD
echo "Check it with 'git show', then publish it: git push --atomic origin main $tag"
