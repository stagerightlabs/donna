#!/bin/sh

# Prepare a release: bump the version, update CHANGELOG.md and commit both on
# a release branch. Pushes nothing. Needs git-cliff.
#
# Merging the release pull request tags it and publishes it on GitHub.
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
git cliff --unreleased --tag "$tag" | grep -q '^- ' || fail "Nothing to release: no change belongs in the changelog"

git switch --quiet --create "release/$tag"
sed -i "s/^version = .*/version = \"${tag#v}\"/" Cargo.toml
cargo update --quiet --workspace --offline
git cliff --tag "$tag" --output CHANGELOG.md

git add Cargo.toml Cargo.lock CHANGELOG.md
git commit --quiet -m "chore(release): $tag"

git show --stat --format='%h %s' HEAD
cat <<NEXT

Check it with 'git show', then open the pull request:

  git push -u origin release/$tag
  gh pr create --base main --title "chore(release): $tag" --body "Sets the version to ${tag#v} and adds its changelog."
NEXT
