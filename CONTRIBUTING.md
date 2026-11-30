# Contributing to peribatt

Thanks for helping. The short version:

1. Read [AGENTS.md](AGENTS.md). It holds every rule a change must follow, for people and AI
   coding tools alike: architecture, the provider contract, Rust rules, the efficiency budget,
   testing, and the branch and release rules.
2. Work on a new branch (`fix/…`, `feat/…`, `docs/…`) and keep the change small and focused
   on one thing. `main` only changes through pull requests, and only the maintainer merges.
3. Bump the version: in `Cargo.toml` (`[workspace.package]`) and in
   `crates/windows/peribatt.exe.manifest`. Every merge publishes a release, so each pull
   request needs a version that has not been released yet. Bump the patch for fixes, docs and
   CI, the minor for features.
4. Run the checks before you send it:

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\check.ps1
   ```

   On Linux or macOS: `sh scripts/check.sh`.
5. Open a pull request. In the description, say what changed, how you verified it (which OS,
   which device, or "not run on hardware") and what you could not verify.

## Reporting a device

The most useful contribution right now is data from devices nobody has tested yet. Run
`peribatt-cli --json`, then open an issue with:

- the output,
- the device model and how it is connected (receiver, cable, Bluetooth),
- the battery level the vendor's app shows at the same moment.

Never send commands to a device yourself to "try" a protocol unless you know they are
read-only. See AGENTS.md, section 3.

## License

By contributing you agree that your contribution is dual licensed under the MIT and
Apache-2.0 licenses, as described in the README, without any additional terms or conditions.
