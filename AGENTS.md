# AGENTS.md

Rules for anyone changing peribatt: people and AI coding agents alike. Read this whole file
before your first change. If a rule here conflicts with a request, say so instead of
silently breaking the rule.

peribatt shows the battery of wireless peripherals (mice, headsets, keyboards) in one place,
without the vendors' apps. It runs all day from logon, so it must be **correct, quiet and cheap**.

## 1. Project map

| Crate | Package | Role | Platforms |
|---|---|---|---|
| `crates/core` | `peribatt-core` | Data model, `Provider` trait, one provider per vendor, HID access (hidapi), config, log, saved state | Windows, Linux, macOS |
| `crates/i18n` | `peribatt-i18n` | Every user-facing text, in English and Spanish | Windows, Linux, macOS |
| `crates/windows` | `peribatt` | Taskbar widget, tray icons, menu, alerts, autostart | Windows only (stub `main` elsewhere) |
| `crates/cli` | `peribatt-cli` | Prints readings as text or JSON | Windows, Linux, macOS |

Data flows one way: provider thread → `Update` over a channel → `store::DeviceStore` →
`Event`s → front-end drawing. Providers never touch UI; front-ends never touch devices.

The device rules (how long a stale value stays visible, when a low-battery alert fires, the
display order) live in `peribatt_core::store`, without UI code and with time passed in. A
front-end only reacts to the store's events. In `crates/windows`, `tray.rs` coordinates,
`menu.rs` and `notify_icon.rs` wrap the shell, `widget.rs` draws the taskbar widget, and
`gdi.rs`, `render.rs` and `palette.rs` are the drawing layer.

## 2. Definition of done

A change is done only when all of this is true:

1. `scripts/check.ps1` (Windows) or `sh scripts/check.sh` (Linux/macOS) passes. It runs
   `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` and `cargo test`.
2. New logic has tests (section 7). Bug fixes come with a test that failed before the fix,
   when the bug is reachable from pure code.
3. Docs match behaviour: module `//!` docs, `README.md`, config comments, CLI `--help`.
4. You state what you verified and how: on which OS, with which device, or "not run on
   hardware". Never claim a device works if you did not see a real reading.
5. It lives on its own branch with a pull request, and the version is bumped (section 10).
   Nothing reaches `main` any other way.

Never make the checks pass by weakening them: no deleting or `#[ignore]`-ing tests, no
removing lints, no bare `#[allow]`. A lint that is wrong for one spot gets
`#[expect(clippy::name, reason = "why it does not apply here")]` on the smallest item.

## 3. Architecture rules

- **`peribatt-core` is platform-independent.** No `windows-sys`, no Win32 types, no UI.
  OS-specific code there is the exception and must sit behind `#[cfg(...)]` in one small
  module with a portable signature.
- **Core returns data, not sentences.** User-facing text belongs to the front-ends, so it can
  be translated (section 8).
- **One provider per vendor or protocol**, in `crates/core/src/providers/<vendor>.rs`,
  implementing `model::Provider`. Register it in `providers::build`.
- **Talk to devices only through `hid::interfaces()` / `hid::HidDevice`**, or the vendor's
  local API. Never call an OS HID API directly from a provider.
- **Front-ends depend on `peribatt-core` only.** They do not reach into provider internals.
- **Keep one blocking thread per provider.** It is simple, isolates slow or broken devices, and
  is easy for contributors to reason about. Do not introduce an async runtime.

### Provider contract

A provider must:

- **Report only devices that are positively identified.** If you cannot tell that the device
  is really there and is really this model, report nothing. A false "disconnected" or
  "charging" for a device the user does not own is a bug. Vendor/product ids can be shared
  across brands (for example 05AC:024F is used by Apple and by keyboards in Mac mode), so
  confirm with a second signal when ids are generic.
- **Use a stable `key`** (`"vendor:model"`). It identifies the device across restarts and in
  the user's config.
- **Return within a few seconds.** Use timeouts on every I/O; never loop forever.
- **Never panic.** Return an error; the caller turns it into a quiet state.
- **Only send commands that are known to be read-only.** Never send undocumented or write
  commands to a user's hardware. Document where each command comes from.
- **Document the protocol at the top of the file:** what is sent, what comes back, which
  device and firmware it was verified on, and what is still unverified.

## 4. Rust code rules

### Errors and panics

- No `unwrap()` outside tests. `expect("…")` only for true invariants, with a message
  that says why it cannot fail.
- Use typed errors (an `enum`) for failures the caller must distinguish, such as "vendor app
  not running" versus "protocol error". Strings are for display only.
- Expected conditions (device asleep, vendor app closed) are states, not errors.
- Log a failure once per outage, not on every poll. Never log personal data.

### `unsafe` and FFI

- `unsafe` lives only where FFI requires it: Win32 calls in `crates/windows`, and nowhere in
  providers.
- Every `unsafe` block has a `// SAFETY:` comment explaining why each precondition holds.
- Check every Win32 return value that can fail. Never build a slice from a pointer that
  was not checked for null and whose length was not checked.
- Wrap OS resources (GDI objects, DCs, icons, handles, windows) in a type that frees them in
  `Drop`. One owner per handle. No manual release on each return path. `crates/windows/src/gdi.rs`
  has the existing wrappers (`MemDc`, `Selected`, `GdiObject`, `Dib`, `Icon`); use them.
- Keep `unsafe` blocks as small as possible. Put the logic outside them.

### Style and structure

- `rustfmt` decides formatting (`rustfmt.toml`). Do not hand-format against it.
- Functions do one thing. If a function needs comments to separate its parts, or goes past
  about 50 lines, split it.
- Name constants instead of using magic numbers, and put units in names
  (`POLL_INTERVAL`, `TIMEOUT_MS`, `BATT_W` in 96-DPI pixels).
- Avoid `as` for conversions that can lose information. Use `From`/`TryFrom`, or a small
  helper that documents its rounding or saturation.
- Make items `pub` only if another crate uses them; otherwise use `pub(crate)` or private.
- Comments explain why, not what. Module `//!` docs explain the module's purpose, its
  non-obvious decisions, and the facts that were verified on real hardware.
- No duplicated logic. Colors, thresholds and status text each have one source.

### Design patterns

Use a pattern only when it removes a concrete problem you can point to:

- **Strategy**: the `Provider` trait lets vendors vary without touching the UI.
- **RAII guards**: OS handles.
- **Explicit state machine**: device state (fresh, stale, disconnected, low-battery alerted),
  kept free of Win32 so it can be tested.

Do not add layers, traits or generics for hypothetical future needs. Prefer plain functions,
plain data and composition.

### Dependencies

- Prefer `std`. Every new crate needs a reason in the change description: what it replaces
  and why it is worth it.
- Enable only the crate features you use. Pin versions in `Cargo.toml`.
- No network access other than a vendor's own **local** API (for example G HUB on
  `127.0.0.1`). No telemetry, no update checks, no analytics.

## 5. Efficiency budget

The app runs all day, so these limits are requirements:

| Metric (Windows, app idle, 3 devices) | Limit | Measured 2026-11-29 |
|---|---|---|
| CPU | < 0.1 % of one core | 0.035 % |
| Private memory | < 10 MB | 2.2 MB |
| GDI objects / handles | Stable over time (no growth) | 9 / 165, stable |

- Do no work when nothing changed: do not redraw, re-place windows, allocate or write files
  without a reason.
- Prefer OS events (device arrival and removal, theme change, DPI change) to polling. Poll
  only what has no event, and never more often than every 10 s. On Windows, plugging or
  removing any device (`WM_DEVICECHANGE`) already triggers a refresh of every provider, so a
  provider never needs a short interval just to notice a device appearing.
- Keep blocking work off the UI thread: no process spawns, file I/O or network there. The
  widget lives inside the taskbar, so a blocked UI thread stalls Explorer's input.
- For a change that touches polling, rendering or threads, measure CPU, memory and GDI
  before and after, and report the numbers. One way, with the app running:

```powershell
$p = Get-Process peribatt; $c0 = $p.TotalProcessorTime; Start-Sleep 120; $p.Refresh()
"{0:N3} % CPU, {1:N1} MB private" -f (($p.TotalProcessorTime - $c0).TotalMilliseconds / 1200), ($p.PrivateMemorySize64 / 1MB)
```

## 6. Windows front-end specifics

- The widget is a layered child window of `Shell_TrayWnd`. It needs the embedded manifest
  (`crates/windows/build.rs`); without it, window creation fails. When the workspace version
  changes, update `assemblyIdentity version` in `peribatt.exe.manifest` too.
- It must survive the taskbar being recreated (`TaskbarCreated`), theme changes, DPI
  changes and a missing taskbar (fall back to tray icons).
- Visual changes: run `peribatt --snapshot <file>.bmp` before and after, and look at both.
  The output must be identical if the change was not meant to be visual.

## 7. Testing

- **Pure logic is unit-tested**: protocol encoding and decoding, JSON parsing, state rules
  (stale, low-battery hysteresis, ordering), formatting, config parsing.
- **Separate I/O from logic.** A provider parses bytes or JSON with a pure function (tested
  against recorded samples in `tests/fixtures/`). Device I/O goes through a small seam that
  tests can fake.
- **Inject time.** Logic that depends on "now" takes `now` as a parameter.
- **Tests must not touch real devices, the network, the user's config folder or the
  taskbar.** Hardware checks are manual: report them as described in section 2.

## 8. Language and user-facing text

- Code, identifiers, comments, docs, commit messages and log lines are in **English**.
- User-facing strings (menu, tooltips, alerts, CLI output) live only in `peribatt-i18n`:
  fixed texts in `Msg`, formatted ones as methods of `Text`. Never write them as literals
  in a front-end or in core. English is the base language; Spanish is a translation.
- Every text is a `match` over `Lang`, so a missing translation does not compile. A new
  text must be added in every language in the same change.
- JSON output is data and is never translated.

## 9. Rules for AI agents

- Read this file and the module docs of every file you change before editing.
- Keep the change to what was asked. If you notice something else, report it; do not fix
  it on the side.
- Do not invent device protocols, ids or vendor API fields. Cite the source (vendor tool,
  open-source project, capture), or mark the item as unverified in the docs.
- Ask before sending any new command to real hardware, and before adding a dependency.
- Do not run the app, the CLI or device probes unless asked. They talk to the user's real
  devices and taskbar.
- Before you say you are done, run the check script and report its result. Also list
  anything you could not verify.
- Never commit to `main`, never merge a pull request and never approve one. Open the pull
  request and stop: the maintainer reviews and merges (section 10).

## 10. Branches, pull requests and releases

- **`main` only changes through pull requests.** Every change, however small, goes on a new
  branch named `type/short-description` and is proposed as a pull request. `main` is
  protected: no direct pushes, no force pushes, and the CI must pass before merging.
- **Only the maintainer merges.** Merging is the approval. Contributors and AI agents open
  the pull request, answer review comments and push fixes to the same branch; they never
  merge.
- **A pull request describes itself:** what changed and why, how it was verified (OS,
  device, check script), and what was not verified.
- **Every merge to `main` publishes a release.** `.github/workflows/release.yml` builds and
  publishes `vX.Y.Z` with the Windows widget and CLI (zip) and the CLI for Linux and macOS
  (tar.gz), each with a SHA-256 file.
- **So every pull request bumps the version, and the branch type decides which number**,
  counting from the latest release:

  | Branch type | Number that goes up | Example |
  |---|---|---|
  | `fix/`, `ci/`, `chore/`, `docs/`, `refactor/`, `perf/`, `test/`, `build/` | last (patch) | 0.2.0 → 0.2.1 |
  | `feat/` | middle (minor) | 0.2.1 → 0.3.0 |
  | `release/` | first (major) | 0.3.0 → 1.0.0 |

  Run `sh scripts/bump-version.sh` once on the branch: it writes the right version to
  `Cargo.toml` (`[workspace.package]`), `crates/windows/peribatt.exe.manifest` (same number
  plus `.0`), `linux/plasma/peribatt/metadata.json` (same number) and `Cargo.lock`. The CI
  job `version` (`scripts/check-version.sh`) fails if the version does not match the branch
  type, or if the three files disagree. A branch whose
  name has no known type fails too.

## 11. Known deviations (do not copy these)

The current code does not meet every rule yet. These items are being fixed. Do not use them
as examples, and remove each one from this list when it is fixed:

- Provider errors are `Result<_, String>` instead of typed errors (section 4). Only
  `hid::HidError` is typed so far.
- The KDE Plasma widget repeats the `DeviceStore` rules (store.rs) and the colors and
  thresholds (palette.rs) in `linux/plasma/peribatt/contents/ui/logic.js`, because QML
  cannot call Rust. A change to either must be made in both places until the CLI can stream
  the store's view to the widget.
- The Plasma widget's texts ("Refresh now", "No devices found yet") go through KDE's
  `i18n()` instead of `peribatt-i18n`, and have no Spanish translation yet.
