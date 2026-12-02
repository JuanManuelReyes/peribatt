#!/usr/bin/env sh
# Versioning rules (AGENTS.md, section 10). Every merge to main publishes vX.Y.Z, and the kind
# of change, taken from the branch name `type/description`, decides which number goes up
# from the latest release:
#
#   fix, ci, chore, docs, refactor, perf, test, build  ->  last number    0.2.0 -> 0.2.1
#   feat                                               ->  middle number  0.2.1 -> 0.3.0
#   release                                            ->  first number   0.3.0 -> 1.0.0
#
# Usage:
#   sh scripts/check-version.sh --print            the version in Cargo.toml
#   sh scripts/check-version.sh --next <branch>    the version that branch must carry
#   sh scripts/check-version.sh <branch>           check Cargo.toml, the Windows manifest and the widget
# `--next` and the check need the GitHub CLI (`gh`) to find the latest release.
set -eu
cd "$(dirname "$0")/.."

fail() {
    echo "::error::$*" >&2
    exit 1
}

current() {
    sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' Cargo.toml | head -n 1
}

# The newest release, draft or published, without the leading "v" (empty if none). Drafts
# count: a release still being built already owns its number.
latest_release() {
    gh release list --limit 1 --json tagName --jq '.[0].tagName // ""' | sed 's/^v//'
}

# Which number a branch bumps, from its `type/` prefix.
level() {
    case "${1%%/*}" in
        fix | ci | chore | docs | refactor | perf | test | build) echo patch ;;
        feat) echo minor ;;
        release) echo major ;;
        *) fail "branch '$1' must start with fix/, ci/, chore/, docs/, refactor/, perf/, test/, build/, feat/ or release/" ;;
    esac
}

# bump <version> <level>
bump() {
    major=${1%%.*}
    rest=${1#*.}
    minor=${rest%%.*}
    patch=${rest#*.}
    case "$2" in
        patch) echo "$major.$minor.$((patch + 1))" ;;
        minor) echo "$major.$((minor + 1)).0" ;;
        major) echo "$((major + 1)).0.0" ;;
    esac
}

# The version branch $1 must carry. Before the first release, the current one.
expected() {
    lvl=$(level "$1")
    released=$(latest_release)
    if [ -z "$released" ]; then
        current
    else
        bump "$released" "$lvl"
    fi
}

check() {
    version=$(current)
    [ -n "$version" ] || fail "no version found in Cargo.toml"
    manifest=$(sed -n 's/.*name="peribatt" version="\([0-9.]*\)".*/\1/p' crates/windows/peribatt.exe.manifest)
    [ "$manifest" = "$version.0" ] ||
        fail "crates/windows/peribatt.exe.manifest says $manifest; it must be $version.0 to match Cargo.toml"
    widget=$(sed -n 's/.*"Version": "\([0-9.]*\)".*/\1/p' linux/plasma/peribatt/metadata.json)
    [ "$widget" = "$version" ] ||
        fail "linux/plasma/peribatt/metadata.json says $widget; it must be $version to match Cargo.toml"
    want=$(expected "$1")
    [ "$version" = "$want" ] ||
        fail "a '${1%%/*}' branch must carry version $want (latest release: v$(latest_release)), but Cargo.toml says $version. Run: sh scripts/bump-version.sh"
    echo "version $version: right for a '${1%%/*}' change, manifest and widget match"
}

case "${1:-}" in
    --print) current ;;
    --next) expected "${2:?usage: check-version.sh --next <branch>}" ;;
    "") fail "usage: check-version.sh --print | --next <branch> | <branch>" ;;
    *) check "$1" ;;
esac
