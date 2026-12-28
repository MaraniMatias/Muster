# AGENTS.md

Muster is a native Rust desktop application. The root is a Cargo workspace of
two crates: the app and the core.

## Layout

```text
Cargo.toml        the workspace: the app + core, and the [patch.crates-io] table
app/              muster            the app: GPUI Kit, VT grid, keyboard, sidebar, lifecycle
app/src/          the app's source, and the tests that pin its rules
app/assets/       the icon and the fonts the app draws with
core/             muster-core   PTY + workspace shapes + Git discovery, and the shapes the app's own files hold. No toolkit.
vendor/           the vendored crates the RustSec audit hash-pins
scripts/          release gate and packaging for both platforms, the RustSec audit and the vendored-crate hash pins
docs/             product behavior, decisions, rules, validation, release notes and README images
```

## Where the documentation lives

Use the guide that answers your question. For releases, start with
`docs/release-safety.md` and use `docs/native-validation.md` for manual checks.

- **`docs/product.md`** — the behaviour contract: the layout, the native UI
  design system, the sidebar and the workdir order, the Files panel, the
  window's own size, the document pane, the file tree, the delimited table, the
  diff origins and the diff header, the review composer and the review delivery
  lifecycle, the Pi integration, the preferences panel, the
  tooltip, terminal links, terminal images, the macOS bundle and distribution.
  Read it before changing anything a person sees.
- **`docs/decisions.md`** — why the tree is the way it is: the motion-off
  decision and the elastic scroll, the palette and row-height reasoning, the two
  syntax tables and the one-version grammar, the file-icon palette and
  generator, and the Linux client-side decorations and Windows statement.
  Read it before undoing something that looks arbitrary.
- **`docs/rules.md`** — the coding rules: development and verification, where a
  module belongs, versions, stored shapes, the security and audit gate, and the
  vendored parser. Read it before writing code.

Each file opens with an index of its sections.

## Rules you must not work without

These are the rules that must be in front of you on every session. The full
text, with the reasoning and the tests that pin each one, is in the file named
beside it.

**Toolchain** (`docs/rules.md` → Development and verification)

- The toolchain is pinned in `rust-toolchain.toml`. Run it explicitly, as the
  scripts and `docs/release-profile-benchmark.md` already do:
  `rustup run 1.100.1 cargo …` and `rustup run 1.100.1 rustc …`, then confirm
  both report 1.100.1. Do not select it by putting a directory on `PATH`: the
  agent shell refuses a `PATH=` prefix and refuses a `$(…)` command word, and
  `rustup run` needs neither.

**Verification** (`docs/rules.md` → Development and verification)

- `cargo test --workspace` covers both crates. `cargo clippy --locked --workspace
  --all-targets -- -D warnings` and `cargo fmt --all --check` are both clean and
  are expected to stay that way.
- A focused test: `cargo test --locked -p muster-core pty::`.
- Headless UI tests cover only the behavior they exercise. A task that asks for
  Native/Legacy interaction parity is not answered by a passing test run or a
  clean build: say the interactive behavior is unverified unless the intended
  build was actually used, and record the platform, the revision and what was
  observed when it was.

**Where a module belongs** (`docs/rules.md` → Adding to the port)

- A module that no window needs belongs in `core`, even if it came out of the
  old Tauri tree's services. That tree is `pub(crate)`-shaped and its
  types move as one dependency, not as copies.
- A module that draws, takes a key event, or owns a widget belongs in the app
  crate, whose source is `app/src/`.
  The VT parser and the grid are here on purpose: nothing else parses terminal
  output, so a crate for them would have one caller.

**Stored shapes** (`docs/rules.md` → Stored shapes: one shape, no version, and
no migrations)

- The native workspace in `~/.muster` carries no version number. The file’s own shape is the contract: every field
  required, `deny_unknown_fields`, so a file this build cannot read simply fails
  to parse.
- **There is no ladder, because there is no number.** A stored shape is what it
  is: it is changed in place and the change is not a version bump. A file
  carrying a `schemaVersion` key is not this build's file and is refused like any
  other one.
- **A file this build cannot read is refused by name**, never read through
  defaults and never written over. Deleting it starts an empty store.
- **Never write a migration.** No `ALTER TABLE`, no version ladder, no back-compat
  shim, no compatibility reader, no `#[serde(default)]` on a field nothing
  writes. Delete the old path with the change, and leave out a field that exists
  only to read what an older build wrote.

**Versions** (`docs/rules.md` → Versions are v1._._ after the first major
release)

- Version changes, release preparation, tags and publishing require an explicit
  user request. Implementing or fixing a feature does not authorize a version
  bump, even when it changes a stored shape or public contract. Leave versions
  unchanged while the user tests the work.

**Release scope** (read `docs/release-safety.md` before preparing a release)

- Ship exactly three native targets: macOS 15+ Apple Silicon (arm64, DMG
  and ZIP), Ubuntu 24.04 x86_64 (amd64 DEB) and Ubuntu 24.04 arm64 (DEB).
  No Intel Mac build. Keep Ubuntu amd64 and the tests rejecting Intel Mach-O
  binaries in Apple Silicon packages.
- Check the release workflow, finalizer, tests, README and release notes
  together. Use Docker for Linux checks from a Mac; record the architecture.
  A local build or a green CI job is not a published release.
- Validate the exact release commit on all three targets and inspect the retained
  artifact. For releases after v1.12.3, manual desktop checks are optional.
  Report whether they ran. After publication, verify the tag, downloads, notes
  and Latest status on GitHub.

**The audit gate** (`docs/rules.md` → Security, and The vendored parser)

- `scripts/audit-rust.mjs` reads the locked graph of `core/Cargo.toml` and
  `app/Cargo.toml`, refuses any path package it cannot hash-pin, and queries
  OSV. A new path dependency that is not a workspace member will fail the audit
  closed, which is the intent.
- `vendor/alacritty_terminal-0.26.0` is a security backport, not vendored noise.
  `scripts/patched-alacritty.mjs` hash-checks the whole tree, so an edit there
  breaks the audit gate.

**House rules**

- Destructive shell or Git operations, file deletions and public symbol renames
  require explicit approval. Do not stash.
- Stage, commit and push only with explicit user approval. A request to publish
  a GitHub release authorizes these steps for the reviewed release changes only.
  Verify the remote and branch, exclude unrelated changes and never force-push.
  Follow `docs/release-safety.md`. An explicit publication request needs no
  further user confirmation once the required checks pass.
- Code, identifiers, comments and technical artifacts are written in English.
