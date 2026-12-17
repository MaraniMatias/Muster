# 12 · Decision register and implementation handoff

[Guide](README.md) · [Slices](01-roadmap.md) · [Acceptance cases](11-validation.md)

## macOS candidate

**Decision: use `ee1ef12` for local daily testing on Apple silicon.** The
application and dependencies are unchanged from this commit. The latest
lab diagnostics and this guide are worktree changes. Linux validation is
independent and still open. No version bump, integration or publication.

| Check | Result and scope |
| --- | --- |
| Release-profile verification | Rust 1.100.1: 994 regular workspace tests, all seven opt-in tests and three example tests passed. Formatting and workspace Clippy passed. Script tests: 49 passed, two skipped. |
| macOS window | User saw Glass working with Pi and Neovim. The visibility-aware probe returned stable and visible at 1×; an earlier run passed at 2×. |
| Local package | Strict signature verification passed. The bundle and standalone release binary have the same arm64 Mach-O UUID. This does not verify a packaged launch, notification delivery or distribution signing. |
| Locked dependencies | OSV checked 911 versions. Seven informational advisories: instant, paste, rustls-pemfile, ttf-parser, zbus_names, zvariant_derive and zvariant. No exceptions applied. |
| Linux | Both backends are in the locked graph. Neither desktop ran on this host. Follow the [native checklist](11-validation.md#linux-native-checks) and record each session separately. |

For the next macOS pass, use an [isolated profile](00-isolation.md).
Check the packaged app, live Reduce Transparency and Increase Contrast
changes, keyboard-only navigation and full-screen transitions between
displays. The historical records below describe earlier builds; the
[product contract](../product.md) describes implemented behavior.

## Original decision gates

Keep a terminal-first desktop app. Prioritize macOS with a dark blurred shell when safe; deliver a complete, flat Linux treatment. Keep the work backgrounds configurable and preserve user-owned Pi and Neovim visuals. The worktree isolates source changes. No integration, release or real-data experiment has been approved. All decisions below are **open** unless marked otherwise by a later record.

| Gate | Trigger and evidence | Recommended default while open | Slices |
| --- | --- | --- | --- |
| D01 · Root compositing | Can the active toolkit expose a native effect below just the shell, with reliable accessibility signals and without vendor edits? Provide paired native captures, layer inventory and measurements. | Graphite everywhere. A toolkit upgrade, extra platform dependency or change to audited code requires separate review. | G01, G03 |
| D02 · Preference shape | Configurable blur requested. Store the mode and three opacity percentages in the settings document only. | Automatic, 90% each. See the G09 record below. | G03, G09 |
| D03 · Pi blocked | Existing docs and test keep the note empty. Confirm how an explicit trusted block should appear in the new slot without claiming a reason. | Retain neutral baseline until the product change is accepted. Never infer waiting from inactivity. | G05 |
| D04 · Density | Compare compact row heights, toolkit radii and baseline terminal columns at minimum and default sizes. Review proposed shell-only exceptions to the design rules. | Preserve measured rows, system controls, motion policy and 4/8 control geometry. | G02, G04 |
| D05 · Key ownership | Record real propagation across Linux/macOS, Neovim and Pi. Decide separately whether an existing chord may change. | No remap. New switcher via Commands only. | G05, G06 |
| D06 · Switcher scope | Validate need for global sessions versus existing scoped crumbs; verify guarded selection and usable ranking. | Live sessions in this window only; no spawning or persisted history. | G06 |
| D07 · Inspector projection | Can a shared action preserve checkout, effective origin and snapshot identity? Test mismatched source and hidden inspector. | Read-only projection with guarded Open review when not in the matching diff. No direct export from terminal context. | G08 |
| D08 · Wayland | Prove detection, disabled effects and transitions using supported interfaces on more than one compositor configuration. | Flat Linux; no X11 blur promise. Defer without blocking Mac. | After G10 |
| D09 · Worktree preview | Can a preview reuse the same core task sanitation and primary root without side effects? | Existing create form without a guessed absolute destination. | G04 |

Resolve only the gates needed by the next slice. Record why a proposal failed, the safe fallback and the smallest new decision needed. A failed blur experiment is not a reason to delay navigation fixes.

## G00 · Initial baseline at 87c881e — partial

- Candidate: `feat/muster-glass`, same source as `main`. Only the uncommitted guide and design references differ. No app, dependency or settings changes.
- Environment: macOS, `aarch64-apple-darwin`, Cargo and rustc 1.100.1. Coder ran the [focused checks](11-validation.md) with temporary fixtures and `target/glass-lab`. Formatting passed. Core PTY: 31 passed. App: one pass each for panel docking, palette focus restoration, Pi row status, review-copy completion and stale settings save. Total: 36 passed, zero failed. Existing CSV vendor manifest lint warning noted; no vendor change.
- Not run: full workspace suite, Clippy, interactive A00/A02/A04/A08, native compositing and Linux. No lab profile or intended interactive build has been verified. Headless results do not establish keyboard or material parity.
- D01 source check: `window_bounds` requests an opaque window; `WindowState::style` in the [component root](../../vendor/gpui-component-0.13.0/src/root.rs) also fills the surface with the theme background. Changing panel alpha alone cannot prove blur. No supported override has been established yet.
- Next: verify the isolated Mac account or VM and record G00 native observations before launching a material experiment. Trace supported root styling hooks without changing vendor code. Retain Graphite if D01 remains blocked.

## G01 source investigation and G02 palette · 87c881e plus local changes

- GPUI Kit 0.13.0 creates a `base::Root` in `open_window`. In `gpui-base/src/root.rs`, `Root` implements `Styled`, and its render method applies instance style **after** plugin defaults but before decoration. Investigate `Root::update` with a per-window background override in the lab, retaining the original component root and theme. Verify the border decorator, initial frame and workspace fills. This is a candidate seam, not a native test result.
- D01 remains open. No verified live Reduce Transparency path yet. Do not ship blur until the Mac lab checks pass.
- G02 first increment: [theme](../../app/src/theme.rs) uses Graphite panel, selection and UI ink values. Secondary labels use a brighter tint than the illustrative sample to clear 4.5:1 even on selected rows. The window, layout, terminal and syntax palette remain unchanged. No persisted preference.
- macOS arm64, 1.100.1: 22 theme tests passed including selected-path contrast; workspace formatting and all-target Clippy passed. Full workspace tests and interactive A01–A03/A12 not run for this increment. Compare actual title, panel, dialog, diff and table surfaces against the baseline before further geometry work.

## G04 / G07 · Navigation entry points at 87c881e plus local changes

- Added responsive Commands and checkout-aware Files search, sharing the keyboard modal guard. Repository headings give the name priority and reserve the menu slot before fitting the path.
- macOS arm64, toolchain 1.100.1: 247 focused tests passed (sidebar, title bar, panel geometry, palette and new pointer routes), formatting and workspace all-target Clippy passed. No interactive or Linux claims. Next: verify hit zones and title drag with real window controls at compact widths; G04 and G07 remain partial.

## G05 / G06 · Pi badges and session search at 87c881e plus local changes

- D03: static Blocked badge for explicit verified reports. No parser changes. D06: window-local live rows in workspace order, not persisted recency. Use Commands → Switch session…; the picker snapshots status on open and validates membership before and after document transitions.
- macOS arm64, 1.100.1: 246 focused tests passed, including archived-target refusal, session entity retention, Pi status and Neovim control encoding. Formatting and workspace all-target Clippy passed. Existing vendor manifest warnings remain.
- Native Pi and Neovim, Linux parent shortcut capture, dirty-save races and accessibility remain unverified. D05 stays open; no shortcut reassigned.

## G07 / G08 · Reading context and saved-note projection

- Local changes on 87c881e: current reading, bounded table counts, preview hover, draft hint and collapsible Changes list. Notes open the file diff through existing guarded navigation. No delivery shortcut or new stored state.
- macOS arm64, 1.100.1: 166 focused tests passed; formatting and all-target workspace Clippy passed. The first workspace run hit Broken pipe in the OpenCode stopped-service test (core/src/opencode.rs:1385). The isolated rerun and full rerun passed without changes (966 passed, 5 ignored). Cause not established.
- Pending: compact stacked inspector, native reader focus, real Pi paste and Linux checks. No material or shortcut change.

## G09 · Creation preview and persistent shortcut access

- D09 resolved for the preview: the existing draft supplies the primary worktree parent. Core now derives the candidate path for both the UI and the Git worker. Submission still verifies the actual destination. Manual branch edits do not freeze the path. No new stored fields.
- Settings shows the section title and keeps Keyboard shortcuts in the fixed navigation column. Opening help does not write preferences or change sections.
- macOS arm64, toolchain 1.100.1, baseline 87c881e plus local changes: 967 passed (691 app, 272 core, 4 additional), 5 ignored. Workspace formatting and Clippy passed. Native A09/A10, Linux, material capability and accessibility testing remain open. D02 remains deferred until D01 is verified. No appearance setting added.

## G01 · Standalone probe at 87c881e plus local changes

- [A/B probe](03-materials.md) builds separately from the actual workspace. The palette initializer can now take the editor font size explicitly, so the probe need not access user settings. Production startup still supplies the configured size. No backend or vendor changes.
- macOS arm64, 1.100.1: example build, 22 theme tests, 1 example contrast test, workspace all-target Clippy and formatting passed. No full-suite rerun for this increment.
- Pending: native observation in an isolated environment, live accessibility detection and full workspace composition. D01 remains open. Do not expose Glass in Settings yet.

## G03 · Workspace candidate, 87c881e plus local changes

- The user reported the G01 probe working and requested compact rows. The workspace keeps its 32 px title bar and 26 px panel rows. [Material](../../app/src/material.rs) requests blur on macOS only, with a per-window Base root override and one shell tint. The work area is opaque. Linux retains Graphite.
- The workspace observes both Reduce Transparency and Increase Contrast through NSWorkspace. Either selects Graphite. No stored appearance preference or global theme change.
- macOS arm64, Rust 1.100.1: Muster built; formatting, Clippy and the example contrast test passed. The first workspace run hit an openpty error in the sidebar drag test. With two test threads, 970 passed and 5 were ignored. The new headless tests cover the accessibility decision, panel bounds and terminal identity/grid, not AppKit notification delivery or native rendering.
- D01 remains open for the [isolated](00-isolation.md) native workspace check: toggle both settings independently with Pi or Neovim open, verify panel contrast and opaque content, check focus and confirm the grid does not move. Linux runtime untested.

## G03 / G07 / G08 · Offscreen workspace check, 87c881e plus local changes

- macOS arm64, Metal at 2×, Rust 1.100.1. Run `rustup run 1.100.1 cargo test --locked -p muster --lib --target-dir target/glass-lab capture_workspace_surfaces -- --ignored --nocapture`. [The fixture](../../app/src/workspace_visual_tests.rs) prints a fresh directory under `target/glass-lab/visual-*`. It renders the mounted workspace with synthetic data, without starting a login shell or capturing the display.
- The run produced 30 PNGs: 900 × 600 and 1440 × 884, Graphite and Glass over black and white, Files, Changes, stacked, collapsed and reopened. The active underline was missing in the first captures. A pixel check now verifies both tabs after each switch. Selected rows use a stronger blue with 4 px corners at unchanged height.
- Sampled panels and title bar matched: Graphite #1E2229, Glass #070C19 to #353A47. The editor sample stayed #16181D. These are fixture observations, not an AppKit blur, screen-reader or live PTY test. D01 and D04 are still open.
- The 200 px inspector now fits the saved count. A 90% split at minimum height used to put the bottom at 612 px instead of 600. Both extreme splits now fit on resize. A scrollable Changes body reveals the notes when reopened, without changing review delivery.
- Workspace: 972 passed, 6 ignored by default. The Metal test above and the example contrast test passed separately. Muster build, fmt and Clippy passed. No Linux runtime check.

## G03 / G09 · Independent work backgrounds, 87c881e plus local changes

- The request for subtle, adjustable blur supersedes earlier opaque-center guidance. [Interface](09-dialogs.md) controls the amount of the native blur visible behind each pane. No new store, migration, live profile edit or vendor change. Automatic and Glass currently resolve alike on supported Macs. Graphite, unsupported platforms and system overrides are solid.
- Offscreen Metal at 2×, macOS arm64: 54 captures (nine states, two sizes, three treatments). Editor at 90%: #14161A over black and #2D2F34 over white. Its gutter matched. Separate checks used a solid editor, 85% code diff and 93% terminal in the same window. The updated fixture starts a disposable PTY with `/bin/cat` directly, never a login shell. It also renders Settings with a temporary path.
- Rust 1.100.1: 977 workspace tests passed, six ignored by default. The Metal capture and standalone probe tests passed separately. Build, format check and workspace Clippy passed. Native compositor radius, system transitions in an interactive window, live Pi/Neovim and Linux still need independent checks.

## G10 · Coverage review, 87c881e plus uncommitted changes

**Decision: keep the worktree for testing.** The macOS offscreen runs
exercise the mounted workspace. They do not establish runtime parity on
either platform. No publication, version change or clean-profile migration.

| Gallery | Checked in this pass | Remaining evidence or difference |
| --- | --- | --- |
| 01–03 | Disposable cat PTY, Files and Changes, both panel arrangements, focus toggle and return. Same 26 px navigation rows. | No Pi or Neovim interaction, no application-generated Pi status in the capture. Verify first-frame compositing, focus and keyboard routing in a real window. |
| 04 | Session search, Escape, unavailable targets, long lists, stable ranking, 4,096 synthetic rows. | Keyboard review with real running sessions and assistive technology. |
| 05 | Patch, annotation, inclusion counts, narrow recovery controls, simulated delivery outcomes. | No live OpenCode delivery. Review actions stay in the existing toolbar, not a second inspector footer. |
| 06 | Populated draft and Cancel in both sizes; creation and error handling via tests. | No live worktree created for the screenshot. |
| 07–08 | Rendered Markdown, delimited preview, keyboard paging and shared header offset. Diff and preview borrow records and share column windowing. | Very wide inputs still pay initial column measurement. The entirely synthetic fixture is not a personal project. |
| 09 | Interface, section icons, mode, percentages and Apply footer; tests for reset, cancel and failure. | Compact selector rather than mock thumbnails. Test OS accessibility toggles and native focus. |
| 10–11 | Graphite tested via Metal, **not Linux**. | Run on Wayland and X11; check decorations, scaling, clipboard and focus. |

### Reproduction and limits

- macOS arm64, Rust 1.100.1. Use the G03 Metal command above. 96 PNGs: two sizes × four treatments × nine states, plus six extra states under Graphite and Glass over white at each size. RGB checks include a saturated blue backdrop. Inspect the output of the last successful run, not partial captures from an interrupted run.
- Workspace tests with `-- --test-threads=2`: 985 passed, 6 ignored. Each of those six passed in separate groups (Metal and five performance probes). Combined single-thread run with ignored tests timed out after 230 seconds. Build, workspace Clippy with warnings denied, fmt, example contrast test and diff check passed. Node unit tests for the three audit/release scripts: 49 passed, 2 skipped. This does not run the release gate or a network audit.
- `rustup run 1.100.1 cargo test --locked -p muster --lib --target-dir target/glass-lab perf:: -- --ignored --nocapture --test-threads=1` (optimized test profile): warm tree preparation 0.164 ms for 908 rows, diff preparation and render 3.26 ms for 5,000 rows, Rust open/highlight/render 36.39 ms for 3,000 lines, painting snapshot 0.389 ms at 300×100. These are per-operation means, not release frame times or evidence of a speedup. Repeated document opening is the next profiling target.

## G10 · Release-profile verification, 87c881e plus local changes

macOS arm64, Rust 1.100.1. Supersedes the selector-only note above. No
publication, signing or access to a personal workspace. From the worktree:

```sh
rustup run 1.100.1 cargo build --locked --release --target-dir target/glass-lab -p muster --bin Muster --example glass_lab
target/glass-lab/release/examples/glass_lab --smoke
rustup run 1.100.1 cargo test --locked --release --workspace --target-dir target/glass-lab -- --test-threads=2
rustup run 1.100.1 cargo test --locked --release -p muster --lib --target-dir target/glass-lab -- --ignored --nocapture --test-threads=1
```

- Native probe: visible 1280 × 800 window, scale 2. Graphite → Glass → Graphite without a geometry change. No pixel capture of the native desktop. This tests the lab, not the full application or OS notification delivery.
- Workspace: 989 regular tests passed. The six opt-in tests passed separately (five performance tests and one Metal capture). Release Clippy, fmt, example contrast and the application build passed. Two PTYs tested hidden-panel switching and first-key routing; an alternate-buffer child retained its screen across appearance and focus changes. The Pi test uses a controlled foreground process and the status protocol, not the live service.
- Settings: previews and the keyboard picker share one draft. 100 Metal captures, including Graphite and Glass draft states. At 1440 × 884 the 95th percentile of 40 toggle-and-layout samples was 13.55 ms in Glass versus 13.63 ms in Graphite. These are offscreen input/layout timings, **not** display frame rates.
- Release means over 2,000 iterations: 28.56 ms to reopen/highlight/render the 3,000-line fixture, 0.93 ms to redraw the retained editor, 2.10 ms for the 5,000-row diff. An updated sibling now keeps the unaffected parsed file in the same slot. The refresh test waits for the exact added line, not the substring in /dev/null.
- The diff benchmark previously queued 2,000 revisions without draining the test executor. It now drains every 25 generations outside the timed block. Isolated peak RSS fell from about 5.84 GiB to 287 MiB. The final five-test runner used 87.93 s wall, 88.57 s user and 0.47 s system, peak RSS 289 MiB. Neither number represents interactive app memory use.
- Open: real Pi/Neovim together, desktop readability, Reduce Transparency during use, Linux Wayland/X11 and native app CPU/RSS. Only aarch64-apple-darwin is installed here and the Docker daemon was unreachable. Do not infer Linux parity from Graphite. On a Linux host run the same checks except the Metal fixture, once under each compositor, then exercise the actual application in an isolated account. Ctrl+N and Ctrl+/ remain application shortcuts on Linux pending D05.

## G10 · Final regression pass on 87c881e plus local changes

- User observation on macOS: Glass looked good in the probe and the full window; Pi and Neovim both worked and looked good. This does not cover every keyboard shortcut, scale or OS accessibility setting.
- The session picker used to discard a dirty editor before rechecking a closing target. The failing regression now passes. Cancel and an invalid destination preserve the draft. Save writes the file before switching. A valid Discard does not write it.
- Rust 1.100.1, arm64 macOS release: 994 regular workspace tests, all seven opt-in app tests and the example contrast test passed. Workspace Clippy and formatting passed. The PTY stress test opens four waves of six sessions on one backend, resizes during output, checks subsequent input, closes concurrently and checks removal. Five additional consecutive runs passed. This is not a long-duration soak.
- Offscreen 1440 × 884: 40 toggle/layout samples per material, p95 13.98 ms Glass and 13.53 ms Graphite. The separate native `glass_lab --smoke` did not finish its frames in this run, unlike the earlier native check. The probe now reports a failure instead of waiting indefinitely. Repeat on a visible desktop.
- Local macOS bundle built from the release executable. Ad hoc code signature, package metadata, executable and icon verified. No install, launch of the packaged workspace, notification delivery test, signing for distribution or publication.
- Rust audit checked 911 locked package versions. Five informational advisories: instant, paste, rustls-pemfile, ttf-parser and zbus_names. Script tests: 49 passed, two skipped. Linux runtime still unavailable. Keep the worktree separate until native checks are complete.

## G10 · Native window diagnostic on ee1ef12 plus local probe changes

- The previous smoke probe stalled after the first callback with GPUI reporting Hidden. The revised probe never observed a visible window before its deadline on this host. The simulated hidden-to-visible and initially-visible sequences passed, as did the contrast test. No new native visual result.
- Local ad hoc signature verification passed for the existing macOS bundle. Packaging script tests: 21 passed, two skipped, including a passing macOS disk image and installer fixture. The actual packaged workspace was not launched. The Linux daemon was unreachable.
- To close the display check, run the [probe](03-materials.md#standalone-ab-probe) on an awake desktop. Verify the reported size, scale, visibility and material, then inspect the actual backdrop separately.

## G10 · Native macOS result and Linux preflight on ee1ef12 plus local changes

- User-reported macOS run of the visibility-aware lab: PID 45878, Graphite → Glass → Graphite, 1280 × 801, scale 1, stable and visible. This closes the earlier hidden-window retry for that build. The earlier 2× observation was a separate run. Neither proves live accessibility notification delivery.
- The locked Linux x86_64 dependency graph enables both X11 and Wayland. Only the macOS Rust target was installed and neither local Docker socket was reachable. No Linux build, window or keyboard pass is claimed. Use [A12](11-validation.md#linux-native-checks) on the actual desktops.
- At this check `main` was an ancestor of `feat/muster-glass` (0 commits unique to main, 1 unique to the feature). This is not an integration: the follow-up changes remain local.

## Handoff template

Copy this block into a new dated subsection here or into a linked implementation note when authorized. Use one record per slice or independent experiment. Keep sensitive output and literal terminal transcripts out of the repository.

```text
Slice and status:
Candidate revision, branch, uncommitted changes:
Baseline revision and environment:
Intended interaction and current contract:
Changed files and owners:
Gate(s), evidence and approval if required:
Fallback and behavior deliberately unchanged:
Automated checks, match counts and results:
Manual cases, OS/build, backend, scale, fonts, fixture and observed result:
Visual evidence and measured deltas:
Unverified or blocked configurations:
Data, keyboard, accessibility and performance risks:
Docs reconciled:
Next smallest task:
```

### First implementation session

1. Confirm the correct checkout, branch and working tree against [G00](00-isolation.md). Resolve missing lab access before native testing.
2. Record current Side, Below and panels-hidden behavior plus input and review-copy baselines. Keep test status separate from assumptions in this guide.
3. Take D01 alone. Locate the first opaque ancestor that cannot be customized through the active toolkit. If a supported path exists, verify real accessibility fallback before designing preferences. If blocked, leave the experiment out of production and begin Graphite.
4. Do not treat the screenshots as a request to implement every idea simultaneously. Stop after the chosen slice's checks and report evidence, blockers and remaining work.

## Completion criteria

A slice is complete when its owner, state transitions and failure behavior are implemented, focused tests and workspace checks are accounted for, and native claims are backed by the intended build. Record missing native validation as pending rather than silently declaring completion. Existing product documentation and implementation must agree. Review new files and ensure the main checkout is unchanged. The final branch review is not permission to stage, commit, integrate, publish or change versions.
