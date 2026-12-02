#!/usr/bin/env sh
# Sets the version the current branch must carry (rules in check-version.sh) in Cargo.toml, the
# Windows manifest, the Plasma widget's metadata.json and Cargo.lock. Run it once on a new branch, before opening the pull request.
# Usage: sh scripts/bump-version.sh [branch]      (default: the current git branch)
# Needs the GitHub CLI (`gh`) to find the latest release.
set -eu
cd "$(dirname "$0")/.."

branch=${1:-$(git branch --show-current)}
old=$(sh scripts/check-version.sh --print)
new=$(sh scripts/check-version.sh --next "$branch")
if [ "$old" = "$new" ]; then
    echo "already at $new"
    exit 0
fi

# Rewrite through a temporary file: `sed -i` differs between GNU and BSD (macOS).
replace() {
    sed "$1" "$2" > "$2.tmp"
    mv "$2.tmp" "$2"
}
replace "s/^version = \"$old\"$/version = \"$new\"/" Cargo.toml
replace "s/name=\"peribatt\" version=\"$old.0\"/name=\"peribatt\" version=\"$new.0\"/" crates/windows/peribatt.exe.manifest
replace "s/\"Version\": \"$old\"/\"Version\": \"$new\"/" linux/plasma/peribatt/metadata.json
# Record the new version of the workspace crates in Cargo.lock (no dependency changes).
cargo update --workspace --offline --quiet

echo "version $old -> $new"
