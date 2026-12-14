# Muster — coding rules

How to change this tree: where a module goes, how the tree is verified, and
what is forbidden. The behaviour contract lives in `docs/product.md`; the
reasons behind these shapes live in `docs/decisions.md`.

Two sections here carry decisions as well as rules. **The vendored parser** is
the backport record — why the parser is vendored rather than taken from
crates.io — and it is kept here because the hash pin it describes is part of the
audit gate. **Versions are v1._._ after the first major release** is the history
of how the version scheme got here.

## Index

- Development and verification
- Adding to the port
- Versions are v1._._ after the first major release
- Stored shapes: one shape, no version, and no migrations
- Security
- The vendored parser

## Development and verification

- The toolchain is pinned in `rust-toolchain.toml`. Run it explicitly, as the
  scripts and `docs/release-profile-benchmark.md` already do:
  `rustup run 1.100.1 cargo …` and `rustup run 1.100.1 rustc …`, then confirm
  both report 1.100.1. Do not select it by putting a directory on `PATH`: the
  agent shell refuses a `PATH=` prefix and refuses a `$(…)` command word, and
  `rustup run` needs neither.
- `cargo test --workspace` covers both crates. `cargo clippy --locked --workspace
--all-targets -- -D warnings` and `cargo fmt --all --check` are both clean and
  are expected to stay that way.
- Ignored performance checks use `scripts/perf-native.sh`.
  The PTY tests belong to `core`, including its `core/tests/` instance-lock suite.
- A focused test: `cargo test --locked -p muster-core pty::`.
- The native app uses GPUI's `test-support` feature for headless UI coverage;
  `app/src/app.rs` uses it for the window, focus and close-path cases,
  `app/src/sidebar_tests.rs` for the sidebar rows, the worktree dialog and
  the directory picker, and `app/src/titlebar_tests.rs` for the title bar:
  its crumbs, its menus and the window it belongs to.
- `app/src/theme.rs` carries its own tests, so the roles are checked without
  a window. `app/src/state_writer.rs` carries its own too: what the slot
  keeps, drops and flushes is decided without one.
- Headless UI tests cover only the behavior they exercise. A task that asks for
  Native/Legacy interaction parity is not answered by a passing test run or a
  clean build: say the interactive behavior is unverified unless the intended
  build was actually used, and record the platform, the revision and what was
  observed when it was.
- The native workspace lives in `~/.muster/native-workspace.json`, written by
  `core::navigation`. It is **not** the Legacy SQLite database and nothing reads
  the old one. It holds roots, archived checkout ids, the active checkout, the
  sidebar width, the Files panel's width, the column's split and the review
  export location. Live sessions and terminal
  layouts are never written; review notes stay in window memory until exported,
  except for the notes a review sent, which are captured in
  `~/.muster/opencode-rounds.json` so a sent review can be shown and settled
  later. That file is app state like the workspace file, under the same lock and
  the same bounded, non-symlink read.
  It is also capped, and a cap is not a wall: a write that gets close gives up
  what no reader can ask for again, which is the prompt of a settled round, and a
  person can forget delivered reviews from **Settings → Forget delivered
  reviews…** (from any window state; the store is one file). The ordinary action
  keeps SHA-256 fingerprints of canonical note snapshots as `id:digest` claims,
  so unchanged notes remain deduplicated with collision resistance, not mathematical
  certainty. The same confirmation also offers an explicit last-resort reset that
  removes settled rounds and their claims; unchanged delivered notes can then be
  sent again. Neither action touches queued, dispatching or unknown rounds.
  A restart creates a fresh shell in the selected checkout; it never revives
  processes that are gone.
  The window's own size lives in `~/.muster/native-window.json`, written by
  `core::window`: it is the window's frame and not the workspace's, so the
  workspace file's shape does not change when a window is resized.
  These files carry no version at all, so a stored shape is the whole contract: it is
  what it is, a change is made in place, and a file this build cannot read is
  refused by name rather than read through or migrated.
- The preferences live in `~/.muster/settings.json`, written by `core::settings`.
  This is the one store in `~/.muster` that reads a file it does not fully know:
  every field
  defaults, a key this build does not have is ignored, and a size outside its
  documented range is clamped rather than refused, because a preference holds no
  work and the file is deliberately a document a person may open and edit. It
  carries no colour, no theme and no zoom -- one appearance is dark and
  `app/src/theme.rs` is its only authority -- and no review storage, which
  `core::navigation` already persists. A file that does not parse is never
  written over.
- Linux builds need the system development packages the native crate links
  against: Vulkan, X11, xcb, XKB (and its X11 half), freetype and fontconfig. See
  the `linux-build` job in `.github/workflows/ci.yml` for the exact list.

## Adding to the port

- A module that no window needs belongs in `core`, even if it came out of the
  old Tauri tree's services. That tree is `pub(crate)`-shaped and its
  types move as one dependency, not as copies.
- A module that draws, takes a key event, or owns a widget belongs in the app
  crate, whose source is `app/src/`.
  The VT parser and the grid are here on purpose: nothing else parses terminal
  output, so a crate for them would have one caller.
- Reading a checkout's files and writing one are the **same** boundary, in
  `core::files`, for the reason above: a second path to a file on disk is a second
  path policy. Writes of existing checkout files go through `write_preview`.
  Review Markdown export is the deliberate exception: it creates a new file under
  `.muster/reviews` through `export_review_markdown`, which validates the registered
  checkout, rejects symlinks, and creates the export without overwriting. Clearing
  reviews only removes marked app exports from the default cache and refuses workdir
  mode. Workspace state in `~/.muster` is separate and
  `app/src/state_writer.rs` owns it.

## Versions are v1._._ after the first major release

Every version this project shipped until the first major release was
`v0.<minor>.<patch>`. The major stayed `0` until someone said otherwise in a
commit that also did the migration work described below, and a `v1.0.0` was not
a version bump: it was the release where the schema rule below had to already
be in place, so it was its own deliberate act, not a consequence of a
`--bump`. A `v1.0.0-rc.N` tag was that act's candidate rather than the act: the
crate carried the pre-release version the tag named, GitHub filed the release
as a pre-release, and `v1.0.0` stayed unclaimed until the final one shipped.

That commit is the one that published `v1.0.0`, and the schema rule was
already in place when it did: neither stored file carries a version, and a file
that carries one is refused by name rather than read through. Versions from
here are `v1.<minor>.<patch>`.

Both crates of this workspace carry that same version and move together: `muster`
and `muster-core` are versioned as one unit, so they never disagree.

Version changes, release preparation, tags and publishing require an explicit
user request. Implementing or fixing a feature does not authorize a version bump,
even when it changes a stored shape or public contract. Leave versions unchanged
while the user tests the work. The rules below determine the next release's
version only when the user requests that release.

Consequences:

- A breaking change to a stored shape, an IPC contract, a preference key or a file
  format is made in place, and the version moves a minor. Nothing waits for a
  deprecation window, because nothing has to read what an older build wrote.
- There is no "deprecated but still supported" surface, no feature flag guarding a
  rewrite, and no compatibility layer held "one release" for anyone. The old path
  goes in the same commit as the new one.

## Stored shapes: one shape, no version, and no migrations

There is no database in this app. What it keeps is two JSON files in `~/.muster` --
the native workspace and the review round store -- and **neither carries a version
number**. `SCHEMA_VERSION` and `schemaVersion` are gone from both, and the file's
own shape is the contract: every field required, `deny_unknown_fields`, so a file
this build cannot read simply fails to parse. This app is going out again and has
no users but one, so there is no file written by an earlier build that anybody has a
reason to keep working, and a number that could disagree with the shape is a second
thing to keep true.

While that is true:

- **There is no ladder, because there is no number.** A stored shape is what it is:
  it is changed in place and the change is not a version bump. A file carrying a
  `schemaVersion` key is not this build's file and is refused like any other one.
- **A file this build cannot read is refused by name**, never read through defaults
  and never written over. Deleting it starts an empty store.
- **Never write a migration.** No `ALTER TABLE`, no version ladder, no back-compat
  shim, no compatibility reader, no `#[serde(default)]` on a field nothing writes.
  Delete the old path with the change, and leave out a field that exists only to read
  what an older build wrote.

This is not a rule that expires at `1.0.0`. It becomes a question worth a ladder
when somebody else's work is in those files, and that is a fact about who is using
the app rather than about a release number.

## Security

`scripts/audit-rust.mjs` reads the locked graph of `core/Cargo.toml` and
`app/Cargo.toml`, refuses any path package it cannot hash-pin, and queries
OSV. `node --test scripts/audit-rust.test.mjs` covers it. A new path dependency
that is not a workspace member will fail the audit closed, which is the intent.

**An advisory that cannot be fixed here is accepted, and it is named.** The
accepted list in `scripts/audit-rust.mjs` carries the advisory, the locked
packages it covers, and the reason it cannot be reached in this tree. An
accepted advisory is reported on every run, with its reason, and it does not
block the release: it is never silently dropped, and an entry that no longer
applies to the locked tree says so, so the list cannot outlive the advisory it
names. The accepted list is currently empty.

## The vendored parser

`vendor/alacritty_terminal-0.26.0` is a security backport, not vendored
noise. crates.io 0.26.0 is the latest published release and panics on a remotely
triggerable input, and upstream has published no corrected release to move to.
`vendor/alacritty_terminal-0.26.0/PATCHES.md` records the defect and the
one-line fix; `scripts/patched-alacritty.mjs` hash-checks the whole tree, so an
edit there breaks the audit gate.

The `[patch.crates-io]` table lives in the **root** `Cargo.toml`, which is the
workspace's virtual manifest: only the workspace root's patch table is read.
