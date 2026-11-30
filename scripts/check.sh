#!/usr/bin/env sh
# Every gate a change must pass before it is done (see AGENTS.md):
# formatting, lints with warnings as errors, and the test suite.
# Usage (from anywhere):  sh scripts/check.sh
set -eu
cd "$(dirname "$0")/.."

echo "== format";  cargo fmt --all -- --check
echo "== clippy";  cargo clippy --workspace --all-targets -- -D warnings
echo "== tests";   cargo test --workspace
echo "All checks passed."
