#!/usr/bin/env sh
# Packages the Linux or macOS release build of peribatt-cli into dist/ as a tar.gz plus its
# SHA-256 file. Used by the release workflow, and by CI on every pull request so packaging
# problems show up before a merge.
# Usage: sh scripts/package.sh <version> <target>      e.g. sh scripts/package.sh 0.2.0 linux-x64
# Run `cargo build --release --locked --workspace` first.
set -eu
cd "$(dirname "$0")/.."

version=$1
target=$2
name="peribatt-cli-$version-$target"

mkdir -p dist
rm -rf "dist/$name" "dist/$name.tar.gz" "dist/$name.tar.gz.sha256"
mkdir "dist/$name"
cp target/release/peribatt-cli README.md LICENSE-MIT LICENSE-APACHE "dist/$name"
(cd dist && tar czf "$name.tar.gz" "$name" && rm -rf "$name")

cd dist
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
else
    shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
fi
echo "dist/$name.tar.gz"
