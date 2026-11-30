#!/usr/bin/env sh
# Every merge to main publishes a release named after the workspace version (see AGENTS.md).
# So a pull request must carry a version that has not been released yet, and the Windows
# manifest must match it.
#
# Usage:  sh scripts/check-version.sh           check (the release lookup needs the `gh` CLI)
#         sh scripts/check-version.sh --print   print the version only
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' Cargo.toml | head -n 1)
if [ -z "$version" ]; then
    echo "::error::no version found in Cargo.toml"
    exit 1
fi
if [ "${1:-}" = "--print" ]; then
    echo "$version"
    exit 0
fi

manifest=$(sed -n 's/.*name="peribatt" version="\([0-9.]*\)".*/\1/p' crates/windows/peribatt.exe.manifest)
if [ "$manifest" != "$version.0" ]; then
    echo "::error::crates/windows/peribatt.exe.manifest says $manifest; it must be $version.0 to match Cargo.toml"
    exit 1
fi

released=$(gh release view "v$version" --json isDraft --jq .isDraft 2>/dev/null || true)
if [ "$released" = "false" ]; then
    echo "::error::v$version is already released. Bump the version in Cargo.toml and in crates/windows/peribatt.exe.manifest."
    exit 1
fi
echo "version $version: not released yet, manifest matches"
