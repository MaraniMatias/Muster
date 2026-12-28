# Native validation

Use a disposable VM or a separate OS account with no personal mounts, credentials,
SSH agent, synced clipboard or live services. Use independent fixture repositories,
not worktrees of the product repository. Test real Pi only with an authorized test account.

Launch the exact binary by path with `--dev /absolute/path/to/fixture` and check
for **DEV** before editing. [Dev mode](product.md#running-muster-dev) separates
Muster state, not checkout files, Git metadata, shell startup or external services.
Check fixture and profile state before and after each run. If the wrong workspace
opens, stop without saving or resetting it. Never install over an existing copy.

This is a test plan, **not** a results report. Test names below are baseline anchors. Add focused regressions in the nearest existing module. Keep manual results distinct from tests, mockups and static source checks.

## Repeatable fixtures

Use synthetic data in an isolated lab or an existing Rust test harness. Do not copy a personal checkout, credentials, recordings, reviews or shell history. Git fixtures below describe desired **preconditions**, not authorization to change an existing repository.

| ID | Contents |
| --- | --- |
| F1 · Navigation | Independent test repository with main, feat/quick-find and fix/scroll; a second repository with a matching basename; a plain directory; nested root; long branch; Unicode path; live Pi, nvim and shell sessions in more than one checkout. Include folded and unavailable targets. |
| F2 · Input | Disposable PTY input recorder for benign test sequences, known cell markers, alternate-screen and mouse-mode fixture; clean Neovim plus representative config; verified Pi only if available in the lab. Never capture personal keystrokes. |
| F3 · Readers | Markdown with links and fenced code, SVG, Rust text, empty and read-only files, same names in siblings, deep directories, CSV/TSV/PSV with quoted multiline fields and mixed values, wide rows, files at and above existing parser limits. |
| F4 · Review | Changes on both sides, removed file, staged content different from disk, missing named base in the second repository, note on each side, outdated note, draft and delayed completion. Use a disposable export folder and the test clipboard. No external delivery provider is required. |
| F5 · Appearance | Black, white, saturated and patterned synthetic backdrops; 900×600, 1440×884 and a large display; minimum, default and maximum fonts; standard and increased contrast; transparency enabled and reduced. |

## Automated checks

Run from the intended worktree with the project toolchain. Verify versions before tests. The initial filters are examples; select additional tests for the slice. **Verify each filter ran matching tests**. A zero-match command is not a pass.

```sh
rustup run 1.100.1 cargo --version
rustup run 1.100.1 rustc --version
rustup run 1.100.1 cargo test --locked -p muster-core pty::
rustup run 1.100.1 cargo test --locked -p muster --lib the_files_panel_can_be_moved_under_the_sidebar
rustup run 1.100.1 cargo test --locked -p muster --lib command_palette_filters_commands_and_restores_terminal_focus
rustup run 1.100.1 cargo test --locked -p muster --lib a_pi_row_says_what_pi_is_doing
rustup run 1.100.1 cargo test --locked -p muster --lib a_pi_terminal_row_says_what_pi_is_doing
rustup run 1.100.1 cargo test --locked -p muster --lib returning_from_source_restores_the_patch_and_editor_independently
rustup run 1.100.1 cargo test --locked -p muster --lib save_all_rechecks_edits_made_while_another_file_is_being_written
rustup run 1.100.1 cargo test --locked -p muster --lib copying_a_review_completes_only_the_included_notes_without_saving
rustup run 1.100.1 cargo test --locked -p muster --lib a_finished_save_cannot_close_a_replacement_draft
rustup run 1.100.1 cargo fmt --all --check
rustup run 1.100.1 cargo test --locked --workspace
rustup run 1.100.1 cargo clippy --locked --workspace --all-targets -- -D warnings
git diff --check
git status --short --branch --untracked-files=all
```

Review the full diff, including new files (not present in `git diff` by default). Run any additional mandated checks from [rules](rules.md) when their scope applies. Record unrelated baseline failures instead of disabling tests. Cross-compilation or a successful debug build does not establish a working native interaction.

| Test area | Existing anchors | New evidence to add |
| --- | --- | --- |
| Material and theme | [theme](../app/src/theme.rs), [app tests](../app/src/app_tests.rs) | Exhaustive policy table, unknown capability, accessibility precedence, color pair and content-opacity assertions, independent second window. |
| Layout and menus | [sidebar tests](../app/src/sidebar_tests.rs), [app tests](../app/src/app_tests.rs) | Minimum title width, duplicate workdirs, 11/14/20 UI scale, stable action hit region, late resize, selected-hover, hidden focus, no extra PTY. |
| Terminal | [input](../app/src/terminal/input.rs), [Pi status](../app/src/terminal/pi_status.rs), [core PTY](../core/src/pty/mod.rs) | Trusted and unconfirmed states, neutral reset, application key dispatch vs child bytes, paste and unchanged grid after a visual-only update. |
| Picker and readers | [inspector tests](../app/src/inspector_tests.rs), [Quick Find](../core/src/files/quick_find.rs) | Result identity after close/rename, stale source, dirty transitions, empty results, new header route parity, one catalog and one document. |
| Review | [review](../app/src/review.rs), [inspector tests](../app/src/inspector_tests.rs) | Counts, scope, duplicate invocation, snapshot races and failures. |
| Dialogs | [settings tests](../app/src/settings_tests.rs), [navigation tests](../core/src/navigation/tests.rs) | Invalid appearance, unreadable file, delayed save/defaults, preview versus actual location, duplicate creation, Escape while busy. |

Exercise GPUI behavior through actual mounted views, actions, key dispatch and stable test IDs. Await the framework's task/layout completion rather than introducing sleeps. Assert target focus, side effects and retained data, not just the presence of a label. Do not duplicate production logic in tests.

For the optional nonvisual pass, use a separate lab target. These commands
exclude the gallery, do not launch the desktop and do not exercise Linux:

```sh
rustup run 1.100.1 cargo test --locked --release --target-dir target/glass-lab/checkpoint -p muster --lib -- --ignored --skip capture_workspace_surfaces --test-threads=1 --nocapture
rustup run 1.100.1 cargo test --locked --release --target-dir target/glass-lab/checkpoint -p muster-core --lib -- --ignored --test-threads=1
node --test scripts/perf-native.test.mjs
```

## Native acceptance paths

Record the candidate revision and binary hash. Use the same identified
build across cases; earlier task launchers and screenshots are not
evidence for the current candidate.

### A00 · Isolation and identity (F1)

Record branch, HEAD, candidate diff, compiler, binary path and PID. Open a lab-only checkout, move a divider, quit normally and reopen. Confirm the selected profile, fixture state and geometry. Check the original checkout status independently. Stop on writes outside the lab.

### A01 · Material and fallback (F5)

Compare Graphite and Glass on macOS using the [probe](../app/examples/glass_lab.rs) and Muster. Move the window across the test backdrops. The probe’s center stays solid. In Muster check the terminal, editor and diff separately at 90% and 100%: only their default canvas may show the blurred backdrop below 100%. Text, explicit cell colors and controls keep their own opacity. Toggle accessibility while running and before launch. Confirm solid fallback without losing the child. Compare a second window and a cold launch for unexpected transparency. Measure final contrast, not just tokens.

### A02 · Geometry (F1 + F5)

Test Side, Below, sidebar only, hidden, restore, then native window resize, maximize/unmaximize and relaunch. Repeat with saved bounds arriving late and at width/height limits. Check handles at both ends, footer reachability, title drag versus menus, traffic lights and keyboard focus. Verify no unexpected cells lost relative to the same baseline configuration.

### Navigation and focus

A03 · F1

Inspect two equally named workdirs. Reorder by drag, cancel the next drag with Escape, collapse a checkout, reopen it and activate a pin. Verify Home, saved order, selected row, live session identity and focus. Test the workdir, checkout and session crumbs, palette and Settings by mouse and keyboard with a modal already open. One click must never invoke both navigation and close.

### A04 · Pi (F1 + F2)

Start with unconfirmed text, then the trusted session lifecycle, a blocked state, completion, failure and unrelated command. Confirm displayed status belongs to the correct session; no automatic send, focus theft, stuck animation or state leak. Test the fallback when Pi lacks that status signal. Compare a real supported Pi build when available. Distinguish a fixture result from a live result.

### A05 · Neovim (F2 + F5)

On macOS, run the offscreen regression before the interactive pass. It checks
the terminal painter with stacked gutter bars, text, Nerd Font icons and
Powerline separators at 1×, 1.25×, 1.5× and 2×.

```sh
rustup run 1.100.1 cargo test --locked -p muster --lib stacked_gutter_marks -- --ignored
```

In normal and insert mode, check Ctrl+W with a direction, Ctrl+N/P, Ctrl+C/D, Tab, Escape and the [app shortcuts](../README.md#keyboard-shortcuts). Confirm splits, completion, mouse-reporting selection, Unicode, paste confirmation and Escape. Toggle visibility and move the inspector, change display scale and return from Pi. Compare cell markers, terminal dimensions, buffer state and focus. Capture Linux conflicts separately. No successful app action should also inject child bytes.

### A06 · Switcher (F1 + F3)

Search a duplicate session by branch and confirm it. Cancel a second search. Select a terminal from a dirty document without a prompt. Return and check text, caret and scroll. Close the edited row and cancel. Exercise Save, failed Save, Discard and closing with multiple drafts independently. Simulate target exit between selection and continuation. No accidental fallback, lost draft or stale dialog close. Verify keyboard-only recovery with zero matches.

### A07 · Files and readers (F3)

Compare Commands and Files search for identical query, error and canceled worktree change. Collapse a subtree while loading; keep its sibling. Scroll through a large tree with sticky rows both ways. Toggle reading/source, edit and undo to clean, then simulate an external change before save. Keep the draft on failure. Check wide and quoted table rows, truncation, horizontal scroll and a delimited diff. Verify only visible rows plus bounded overscan are rendered.

### A08 · Review round trip (F4)

Compare On disk, Staged and a branch. Change origin during a slow request. Compose on removed and added lines; change a range, insert a newline, save and cancel. Inspect saved versus eligible counts with outdated notes excluded. Copy a single note and verify it stays. Start copying notes A and B with outdated C excluded. Edit and save B and add D before completion. Only A should disappear. Repeat with A open: saving its draft must not overwrite the completed note. Test clipboard refusal and failed export. Paste into the intended lab Pi session only by a separate action. Check the same flow with inspector hidden.

### A09 · Dialogs and safeguards (F1)

Test keyboard traversal, rapid close/reopen during defaults, invalid base, duplicate submission and a creation success in a dedicated authorized fixture. Compare preview and actual destination. Verify an absent repository cannot be substituted. Inspect archive/remove prompts without approving a real deletion. Cover protected and destructive outcomes using existing isolated fixture tests. Exercise confirmation cancellation and folder picker fallback.

### A10 · Preferences (F5)

Open all sections, edit sizes, cancel, reopen and verify no writes. Repeat with Apply, denied save, stale completion, bad JSON, unknown enum and a clean profile. Confirm current Apply behavior remains intact and the chosen appearance resolves on the advertised lifecycle. Move between eligible and ineligible systems without replacing the saved request.

### A11 · Performance and resources (F1–F5)

Compare the same build profile, hardware, scale, viewport, session count and input workload. Record three warmed runs per variant plus a separate cold open. Measure idle redraws, active terminal frame intervals, resize responsiveness, picker latency, memory after repeated open/close, and read counts during tree scroll. Exercise a busy PTY behind a modal. Record tool, duration and median/p95 where meaningful. Proposed investigation trigger: repeatable >10% regression in median or p95 versus Graphite; collect more samples before attributing a noisy result. Any lost input, perpetual idle redraw, unbounded resource growth or new UI-thread scan blocks acceptance regardless of timing.

Record interactive and offscreen results separately for panel toggles, search,
retained editor and diff redraws, and modal input isolation.

### A12 · Accessibility and platform parity (F5)

Run keyboard-only and inspect the native accessibility tree. No dedicated screen-reader pass is required. Inspect names for close, disclosure, dock, note buttons, settings choices and picker results. Check selected-hover, focus-visible, disabled-primary, errors and high contrast. Keep system-owned Linux controls usable in both tiled and floating modes. No new animation. Check every essential action in opaque mode.

## macOS checks without desktop automation

Activate the GPUI test platform's accessibility bridge only inside the
fixture. `accessibility_tracks_panel_visibility_and_the_selected_inspector`
checks the published tree, not VoiceOver. The late-activation test checks
Unicode output, scale and input routing; the hidden-window test exercises
a real PTY behind simulated window presentation events.

To check all offscreen states without keeping images, set
`MUSTER_DISCARD_CAPTURES=1` for the test process. The fixture uses its
own temporary directory under the lab target and removes only that run
on drop. Omit the variable to keep a gallery. Never point a cleanup job
at a profile or another run’s output.

For native testing on an isolated desktop, bring the display out of sleep
and unlock it first. Accessibility is for automating controls and keyboard
input; screen recording is for collecting window pixels. Neither establishes
actual VoiceOver behavior. A human can do the checks without granting
automation access. The packaged app's notification authorization is separate.

## Refresh the README screenshots

On macOS with a Metal device, run this from the repository root at the
revision you want to show:

```sh
rustup run 1.100.1 cargo test --locked -p muster --lib capture_readme_surfaces -- --ignored
```

Check that one test passed. The test renders Muster offscreen with a sample
workspace, review notes and simulated test output. It doesn't capture your
desktop or the system window frame. To change the scenes, edit the README
fixture in [workspace_visual_tests.rs](../app/src/workspace_visual_tests.rs).
Keep it in **Graphite**: Glass has no desktop behind it in an offscreen render.

Inspect the three images below in `target/readme/` before replacing the README
images. Check that the panels are opaque, the terminal shows the final prompt
and the diff selection highlights only the suggested line. Then run:

```sh
cp target/readme/readme-review.png docs/images/review.png
cp target/readme/readme-terminal.png docs/images/terminals.png
cp target/readme/readme-markdown.png docs/images/markdown.png
```

Preview `README.md` and check that each image matches its alt text.
Leave the intermediate captures in `target/readme/`.

## Linux native checks

Use an isolated Linux desktop with an awake display. From the worktree,
build the app and lab with the same locked graph. The example never opens a
workspace or starts a shell.

```sh
rustup run 1.100.1 cargo build --locked --release -p muster --bin Muster --example glass_lab --target-dir target/glass-lab
rustup run 1.100.1 cargo test --locked --release -p muster --example glass_lab --target-dir target/glass-lab
# In a Wayland session:
env -u DISPLAY target/glass-lab/release/examples/glass_lab --smoke=wayland
# In an X11 session:
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET target/glass-lab/release/examples/glass_lab --smoke=x11
```

Require success, the matching GPUI backend, Graphite throughout and
`stable=true, visible=true`. XWayland exercises the X11 client but does
not count as a native X11 desktop run. Record the desktop, window manager,
scale and whether the session is native, nested or virtual.

Then run `target/glass-lab/release/Muster --dev /absolute/path/to/fixture`
in each native session. Check floating, tiled and maximized controls,
clipboard, Ctrl+C, focus restoration and the typed directory fallback.
Request Glass in Preferences, restart, and verify the request is retained
while the window stays solid. The Xvfb package check alone cannot pass A12.

## Reporting matrix

| Environment | Modes to verify | Required notes |
| --- | --- | --- |
| macOS 15 on Apple Silicon | Graphite, Automatic, accessibility fallback | Deployment baseline, scale, Apple window behavior, native frame and key ownership |
| Current macOS on Apple Silicon | Graphite, eligible Glass, reduced transparency and high contrast | Exact OS/build, display changes, fullscreen and activation |
| Ubuntu 24.04 Wayland (x86_64 / arm64) | Graphite; explicit blur experiment only if separately authorized | Desktop/compositor and advertised capabilities, tiling, mixed scaling, Ctrl shortcuts |
| Ubuntu 24.04 X11 (x86_64 / arm64) | Graphite | Window-manager decorations, focus and shortcut routing |

For every cell report **pass**, **fail**, **blocked** or **not run**. Include the case ID and observed behavior, not a generic “works”. Record debug versus bundle explicitly. Do not claim native input parity from the headless suite.
