# Muster Glass · Implementation status and acceptance plan

[Guide](README.md) · [Concept gallery](10-gallery.md) · [Product behavior](../product.md) · [Acceptance cases](11-validation.md)

**Baseline: `923e809` in `feat/muster-glass`.** The first pass established native materials and working interactions. It did not establish visual parity. The second pass prioritizes the macOS workflow: identify a waiting session, switch to it, inspect files, compose a review and return to the same terminal. Linux comes last. The G-series reports remain historical evidence, not a completion checklist for this pass.

## Current work and queued requests

**Checkpoint · 2026-12-26 · macOS arm64 · `1d9491d` · Rust 1.100.1.** This section takes precedence over earlier per-slice instructions. P01–P10 have implementation and automated evidence. P11 has automated coverage, not native sign-off. P12 has not started. An earlier screenshot or an older launcher cannot establish acceptance of this revision.

| Step | Status and next action |
| --- | --- |
| Local checks | **Passed.** Locked workspace: 973 tests (777 app, 191 core, 5 integration). Clippy with warnings denied, formatting and the three Node runner tests passed. All 12 opt-in nonvisual tests passed serially in Release, including 100 editor/PTY cycles and six idle PTYs. The thirteenth opt-in test, the Metal gallery, was deliberately not run. The eight focused checks in [validation](11-validation.md#automated-checks) are a subset, not another eight passes. |
| 1 · Settings preflight | **Verified 2026-12-27** on macOS arm64 over `157a886` (975 workspace tests passed, including two new regressions; Clippy and formatting passed). [Tests](../../app/src/settings_tests.rs) with temporary files and fresh DEV test processes confirm that `both` and `agent` cause a whole-file fallback. Reset and Apply preserve the original bytes. A panel opened before repair also refuses to overwrite the repair. Reopening and restarting with `cd` or `off` restores the other settings. [Manual recovery](../product.md#recovering-an-unsupported-follow-mode). No migration, production behavior change or inspection of personal settings. |
| 2 · Native handoff | **Next.** Use [G00](00-isolation.md) and a fresh, identified Release binary from the final candidate. Record its source revision, hash, DEV profile and fixture identities. The P07, Preview, Drafts and Compact launchers are historical. Use separate disposable fixtures for multi-worktree edits, staged vs disk context, and review export. Do not rely on a specific temporary folder surviving. |
| 3 · macOS acceptance | **Waiting for the user.** Refresh the gallery only when authorized. Run [A01–A12](11-validation.md#native-acceptance-paths) on the same candidate. Recheck saved and dirty files, notes, controls, focus and real Pi. Record native input, IME, materials, trackpad, mixed displays, sleep/wake, relaunch and resource measurements separately. Package launch and OS notifications need the appropriate build and permission. Resolve failures before advancing. |
| 4 · Linux | **Last, on hold.** After macOS acceptance and explicit permission, use [P12](11-validation.md#linux-native-checks). No Linux work, distribution, version change or publication is implied. |

The next macOS CI run is independent evidence, not something local tests can certify. The earlier performance samples below are historical comparisons, not native latency guarantees. No new drag-and-drop work or dedicated screen-reader pass is in scope. Preserve existing controls and native accessibility.

### Implemented work awaiting native checks

- **[P07f.2 · Multiple unsaved files](#p07e-and-p07f--navigation-and-workdir-order)** implemented locally after the preview pass. Verify on the final candidate.
- **[P07i · Range controls](14-diff-ux.md#p07i--range-controls)** implemented locally. Mouse and trackpad validation is still open.
- **[P07g · Expand context](#p07g--expand-context)**, **[P07h · File actions](#p07h--file-actions)** and **[P07j · Review suggestions](#p07j--review-suggestions)** committed locally through `77299b1`.
- **P07k · Review menu** committed through `a5794f9`. **P07l · Glass overlays** committed in `4b52381`. [Release measurements](#post-p07l--release-measurements) refreshed after the feedback pass.
- **Order:** continue independent automated checks first. Defer interactive macOS sign-off until immediately before P12, unless the user requests it sooner. Do not start Linux before that review.
- **[P07d · Inline note editor](14-diff-ux.md#p07d--inline-note-editor)** implemented locally, including collapsible drafts. Manual follow-up on P07i and P07j is still open.
- **[P11b · Cross-screen review](#p11b--cross-screen-review)** implemented and compared. [Workspace](evidence/p11b-workspace.jpg) · [Dialogs](evidence/p11b-dialogs.jpg). Complete the remaining native macOS checks after the feedback pass.
- **[P07c · Diff polish and performance](#p07c--diff-polish-and-performance)** implemented and [visually compared](evidence/p07c-diff-polish.jpg) after [P07b](14-diff-ux.md).
- **P11 · Terminal lifecycle:** automated pass complete. See [results and remaining manual checks](#terminal-lifecycle-and-recovery).
- **Last · P12:** Linux desktop checks wait until all UI/UX work and native macOS validation are complete. Distribution is a separate decision.

**Compact work surfaces · Local follow-up.** Removed the editor's outer inset and matched source and patch toolbars to their pane backgrounds with 2 px edge padding. At 900 and 1440 px, headless bounds and pixel checks cover Graphite and Glass. Compare the terminal, Files and Changes on the final DEV candidate before sign-off.

## P07e and P07f · Navigation and workdir order

**P07e · Return to the same place.** A normal return restores the viewport and selection of an unchanged patch. A deliberate jump to a note waits for the relevant patch, then reveals its old/new anchor once. Missing anchors fall back to the file. An open draft retains its editor and caret; a folded draft stays folded. The editor rereads the file before reusing a clean view. Save, Discard and Cancel gate closing an edited file, not switching views. See [diff](../../app/src/diff.rs), [document](../../app/src/document.rs) and [tests](../../app/src/inspector_tests.rs).

**P07f · Open views in each workdir.** Keep terminals, source files, individual diffs and All changes in opening order. Open file no longer replaces a diff. Reselecting an existing destination does not duplicate or move it. Closing a background row leaves the current view alone. The item breadcrumb follows the same order; included notes remain grouped by path last. The comparison picker keeps its separate job. See [navigation](../../app/src/navigation.rs), [sidebar](../../app/src/sidebar.rs) and [breadcrumb](../../app/src/titlebar.rs).

**P07f follow-up · Temporary rows.** A single click reuses one italic row per kind and workdir. Double-click in the inspector or sidebar, Cmd/Ctrl-click, the first text edit or starting a diff note keeps that destination open. Merely reading, selecting, copying or scrolling does not. Mounted tests cover replacement, separate file/diff slots, promotion and unsaved-work decisions. Navigation tests check slot order and worktree isolation.

**Manual check:** In Beacon → Files, alternate between route.txt and change.txt. Verify only the italic name changes. Double-click the sidebar row, then open src/stops.rs. Repeat in Changes and start a note. Confirm fixed rows survive, and switching worktrees does not replace them.

**P07f.2 · Multiple unsaved files.** Edited documents stay in their slots with a dot. Switching to a terminal, worktree, another file or a diff does not prompt. Closing an edited row asks only about that document. Window close and Quit collect remaining drafts across worktrees. Save all checks each original baseline and stops at the first failure. No autosave or crash recovery. Tests cover same-named files in different worktrees, retaining edits beyond the clean cache, conflict refusal, cancel, discard and background close.

**Manual check:** In Beacon, edit route.txt and change.txt. Visit a terminal, open the diff and return. Verify both markers, cursor and text. Close one background row and cancel. Save one file, check its dot clears, then edit again and quit. Check that the dialog lists both paths; cancel and confirm both drafts remain.

**Bounds.** Window memory only. Dirty editors do not count against the eight clean editor slots. Six inactive diff viewers share a 32 MiB source budget. A cold clean editor opens fresh. For a changed or evicted patch, try its former top source line if available. Do not restore a line selection against a changed revision. Changing the comparison resets parked patches. No persistence changes.

**Automated coverage.** On macOS arm64, Rust 1.100.1, local changes over `84c6a50`: mounted return from diff to source and back (pixel position, focus and selection), expanded All changes, background close, sidebar and breadcrumb navigation to a note on line 350 in another worktree. Navigation tests include out-of-order shell starts, duplicate opens, session removal and launch failure. These tests do not replace interactive acceptance.

**Manual macOS recheck** (pending on a fresh isolated DEV build):

1. Open Terminal A → a long diff → Terminal B → Open file from the same diff. Check the row order and confirm that repeated selection adds no duplicate. Close an inactive row and check the current view.
2. Scroll to a distinctive line, select text, then switch via the sidebar and breadcrumb. Repeat with another file, another worktree, All changes (folded and expanded files), mouse and trackpad.
3. Save a note far below the top, visit a terminal, then click the grouped note. Check the visible card, not just the filename. Repeat with an open draft, a folded draft and the inspector's exact note. Check Save / Discard / Cancel with an edited source.
4. Change a file on disk while away. Check new content, stale anchors and selection. Record build, window size, route and any unexpected scroll or focus movement.

## P07g · Expand context

The [core](../../core/src/navigation/changes.rs) validates omitted rows against both captured snapshots, then supplies a continuous display patch to the [viewer](../../app/src/diff.rs). Native gap arrows reveal 20 lines at a time. The count opens the gap. Toolbar actions show or collapse all loaded context. The original patch remains authoritative for counts, review ranges and output. A missing snapshot, mismatch, truncated parse or limit violation keeps the original patch.

Automated on macOS arm64, Rust 1.100.1 over `84c6a50` + local changes: staged vs working tree, both arrows, whole gap, full context, collapse, copying a revealed line, source-row position, original note coordinates and toolbar bounds at 900 and 1440 px. Manual acceptance pending. In the isolated Stations fixture, select Staged → road.txt. Compare the changes at 50 and 185. Reveal line 110: it should say `station 110`, not `only on disk`. Try both edges, the count, both toolbar controls, Open file and return. Repeat in All changes with the trackpad.

## P07h · File actions

**Implemented locally.** Files opens a document and Changes opens its diff. Cmd/Ctrl-click stays in Muster. Existing destinations reuse their workdir slot. The [context menu](../../app/src/inspector.rs) copies the checkout-relative or absolute path without navigation. Open externally uses the existing validated system opener. The [diff](../../app/src/diff.rs) has the same menu on individual titles and both header variants in All changes. Copy buttons use the relative path. Deleted entries keep both copy actions with external opening disabled.

**Automated checks:** macOS arm64, Rust 1.100.1, local code over `84c6a50`. Mounted tests cover both modifiers, an existing slot, a filename with spaces, deleted and disappearing files, clipboard contents and pinned headers without folding. The capture suite checks menu placement in Files and Changes. No system app was opened by the tests.

**Manual check pending:** in Beacon → main, Cmd-click `src/stops.rs` in Files and Changes. Confirm separate source and diff rows. Right-click and compare both copied paths, then open `route.txt` externally. Repeat on feat/detour: the relative path stays the same; the absolute path changes. Check both the normal and pinned headers in All changes.

## P07j · Review suggestions

**Implemented locally.** Suggest code starts a replacement. The [Markdown renderer](../../core/src/review.rs) keeps comments as quotes and replacements in their own suggestion fences. Mounted tests cover mixed reviews, editing, draft folding, range changes and no-op protection.

**Manual check pending:** in Beacon → Changes → src/stops.rs, add one ordinary comment and one suggestion. Compare both cards. Copy the review and inspect the original excerpt and proposed code. Do not send to a live session. Check the file is unchanged. A successful review copy completes included notes.

## P07g to P07l · Manual feedback

P07g through P07l are implemented locally. Native acceptance remains open.

| Point | Scope and acceptance |
| --- | --- |
| [P07g · Expand context](#p07g--expand-context) | Implemented locally. Verify trackpad scrolling and changing comparisons in the native build. |
| [P07h · File actions](#p07h--file-actions) | Implemented locally. Verify native secondary clicks and the system file association. No editor preference. |
| [P07i · Range controls](14-diff-ux.md#p07i--range-controls) | Implemented locally. A click chooses the nearest end. Dragging and stepping stay on the same side. Both line numbers update in the popover. Verify native pointer precision and tooltip placement before sign-off. |
| [P07j · Review suggestions](#p07j--review-suggestions) | Implemented locally. Verify that a reviewer can distinguish text from replacement code in the editor and copied Markdown. |
| P07k · Review menu | Copy review and Save as Markdown file only. No delivery provider, saved destination, service discovery or automatic sending. Pi remains available. Old local data is untouched. |
| P07l · Glass overlays | The shared popup palette and modal scrim follow the effective material. Headless checks cover Glass/Graphite transitions, contrast on three backdrops, menus and pickers at 900 and 1440 px, and unchanged terminal, editor and diff surfaces. |

**Manual macOS check:** compare Settings, keyboard shortcuts, folder and worktree dialogs, the language picker, alerts and file context menus. Check focus and legibility over light and dark content. Enable Reduce Transparency or Increase Contrast and confirm open menus and dialogs turn opaque. The tint composites over the existing window; it does not create a second native blur layer.

Finish native macOS acceptance before P12. **Linux is last.**

## P01 · What is on screen

[Open the baseline sheet at full size](evidence/p01-baseline.png). Each pair shows the same synthetic task on macOS Metal, first at 1440 × 884 (Glass over white), then 900 × 600 (Graphite). Graphite here is not Linux. The PTY runs `cat`, not Pi or Neovim. The gallery shows intended composition, not an executable specification of the child applications.

| Reference | Observed gap or limit | Compact target and how to check it |
| --- | --- | --- |
| [01 · Pi](images/01-pi.jpg) | Repository paths, branches and sessions have similar visual weight. The user's window shows deep names losing context. Counts, notes and delivery are split across regions. | **P03–04, P07.** Give repository, branch and session distinct alignments. Keep the active terminal and blocked count visible without hovering. Test two repos with duplicate branch names, a folded worktree and a dirty file. Never synthesize agent state. |
| [02 · Neovim](images/02-neovim.jpg) | Stacking works. Files and Changes use a line below the active label. Search is icon-only. The reference has a segmented switcher. | **P02, P05–06.** Use one compact switcher in both docks. Verify minimum split, deep navigation and editor splits. No extra frame may consume terminal cells. |
| [03 · Focus](images/03-focus.jpg) | Panels can be hidden. The fixture does not demonstrate a live editor, two worktrees or resizing across displays. | **P03, P05.** Make the return action evident. Toggle twice, verify the same PTY and first input, alternate screen, mouse coordinates, and restored split. |
| [04 · Sessions](images/04-switch.jpg) | The picker ranks results and preserves keyboard actions, but concatenates context into a line. A single fixture row hides collisions and long-name truncation. | **P05.** Separate program, terminal, worktree and state. Keep matching and tie order. Capture 0, 1 and many results, plus a closing target during a dirty-editor prompt. |
| [05 · Review](images/05-review.jpg) | The list groups by folder; filenames start with raw Git letters. The output action is in the toolbar, not the inspector footer. A wide annotation can compete with source. | **P06–07.** Keep single-line rows, file glyphs, raw markers and real totals. Use directory context to disambiguate duplicates. Expose included vs saved counts and destination without competing actions. Reuse the existing delivery guard; no export from the wrong checkout. Verify no notes, range draft, stale, busy, failed and retry states. |
| [06 · Worktree](images/06-worktree.jpg) | Task, branch, base and destination exist. The context line does not establish root and branch hierarchy like the reference. | **P04, P09.** Make the repository, base and resolved destination distinguishable. Check long paths, manually edited branch, invalid names, failed creation, archive and removal while busy. Keep all refusal paths. |
| [07 · Markdown](images/07-markdown.jpg) | Reading mode is a label beside Source rather than a paired choice. The search entry is less prominent than the target. | **P06, P08.** Reuse the compact mode treatment where both modes really exist. Check links, code blocks, long paragraphs, external edits, source selection and return without losing changes. |
| [08 · Table](images/08-table.jpg) | The table is dense, but narrow cells, uniform left alignment and subdued row boundaries make numeric comparison difficult. | **P08.** Improve header separation and alignment for reliably numeric columns. Preserve strings, leading zeros, Unicode, pinned headers, column windowing, keyboard scrolling and raw source. Test sparse and very wide data. |
| [09 · Settings](images/09-settings.jpg) | Previews and a picker share a draft. At minimum height extra controls compete for space; the preview does not prove an option affects the mounted UI. | **P09.** Test each preference from draft to rendered effect. Check Cancel, Reset, Apply failure, accessibility veto, keyboard order, errors and a visible footer at both sizes. Keep the three independent opacity controls. |
| [10 · Linux Pi](images/10-linux-pi.jpg) | No Linux desktop capture. The Graphite fixture only checks the palette on macOS. | **P12.** Check visible controls, contrast, process states and the directory chooser on X11 and Wayland. |
| [11 · Linux Neovim](images/11-linux-neovim.jpg) | No Linux keyboard or compositor observation. A macOS key encoder test cannot prove desktop routing. | **P12.** Verify tiled and maximized geometry, IME, Ctrl combinations, selection, focus and clipboard. Record XWayland separately. Never remap shortcuts from an image. |

## P02 · Shared compact geometry

Use [theme::compact](../../app/src/theme.rs) for matching roles, in logical pixels. The typography, icon and hit target need not have the same size. Do not apply a global zoom or scale the terminal, editor, patch or data records with navigation tokens.

| Role | Size | Invariant |
| --- | ---: | --- |
| Navigation, tree and change row | 26 | One visual row equals one hit target and one scroll step. The sticky copy uses the same measurement. |
| Section strip and title bar | 32 | The stacked height calculation subtracts the actual strip height. |
| Segment and labeled search | 24 | Retain the button, accessible name, selection and keyboard semantics. |
| Control corner / content inset | 4 / 8 | Use spacing to group controls, not a card per row. |
| Row text / file glyph | 13 / 14 | Preserve a readable filename, status and counts. A folder reserves a 16 px fold slot. |

### First application: Files and Changes

[Open the comparison](evidence/p02-inspector.png). Left: references 01 and 07. Middle: `923e809`. Right: P02. Crops are scaled for comparison. The last column adds synthetic Git statistics to exercise the existing totals renderer; the first fixture supplied no line counts. The production data source has not changed.

![Inspector comparison: reference, previous UI and compact UI](evidence/p02-inspector.png)

- The filled selection identifies the active segment. The full change count remains available on hover when the strip shows `999+`.
- At side widths of 260 px or more, **Find files…** opens the existing search dialog. It is a button, not a fake inline editor. A narrower or stacked inspector uses the same named magnifier action. Wide Files spends one extra 32 px band on discovery; stacked mode keeps the height for results.
- **All changes** shows the existing shortcut. A changed file retains its one-line presentation, raw Git marker at x=22 and counts. Long parent paths remain in the tooltip and group heading. The mock's second line per file is not required.
- The release-profile geometry test checks 200, 260 and 480 px side widths and the stacked arrangement, including a four-digit count. The Metal test samples selected fill and checks the accessible selected state. A visible 24 px segment and the original 26 px row stride are separate assertions.
- Open: native hover, keyboard traversal, high contrast, transition across the width threshold during a drag, and long localized labels. No claim of a completed Files or review migration.

## P03 · Window and title bar

[Compare references 01, 03 and 07 with P02 and P03](evidence/p03-titlebar.png).
All captures use the same synthetic workspace. The system traffic lights
are absent from offscreen rendering. Only the first row in each group
marked Reference is a concept; the 900 px pair has no mock.

![Window controls, path, focus and constrained width](evidence/p03-titlebar.png)

- The panel action stays next to the native inset in both modes. In wide
  macOS layouts the path starts over the work area, with a cap for wide
  sidebars. Focus mode reclaims the gap. Commands is a compact rounded
  button with the existing shortcut, or just a magnifier below 1140 px.
- Folder, branch and current item use the same 13 px labels and 24 px
  targets. A document label still opens its checkout's terminal list.
  The comparison origin remains a searchable choice, not a new button.
- Closed menus no longer build result lists. The current comparison
  label does not enumerate local branches. A single foreground status
  sample supplies both terminal label and glyph.
- Verified in the release profile at 900, 1139, 1140 and 1440 px with
  a long path. Tests cover DEV clearance, menu switching, session
  restoration, focus, comparison and a 48 px minimum drag strip. The
  separate Metal fixture checks path position with panels and in focus.
  At 1440 px, 40 offscreen toggles per material measured p95 13.75 ms
  Glass and 13.71 ms Graphite. This is not a display frame-rate claim.
- Still open: native drag and double-click, traffic-light clearance in
  fullscreen transitions, mixed displays, real keyboard traversal and
  the next pass on the work-area frame. Do not add terminal padding or
  a second title bar to imitate the larger concept.

## P04 · Sidebar hierarchy and agent status

[Compare reference 01, P03, P04 and the folded case](evidence/p04-sidebar.png).
The three app crops use a 240 px sidebar at 1440 × 884 over a white test
backdrop. The comparison scales the crops to the same width. The P04
fixture also supplies completed Git status for the active checkout; the
original crop had line totals only.

![Repository, worktree and agent states before and after the compact pass](evidence/p04-sidebar.png)

- A disclosure, folder and visible actions identify each repository.
  Headers share the 32 px strip height. Branches move one step inward;
  a guide joins the child rows. The active branch stays bold but only
  the active child owns selection. **New terminal** aligns with the
  session glyph and label without narrowing the hit area.
- The active branch can show a file count without hiding the Git signs.
  Both readings can arrive in either order. Hover and keyboard focus
  reveal the original line totals. No extra Git process runs for a row.
- A working Pi shows a green status and activity glyph; a blocked Pi
  shows a static question glyph and warning text. At 240 px an initial
  version shortened `fix/scroll` to make room for the warning. The final
  compact badge keeps the branch, count, line totals and close control
  together.
- Verification: macOS arm64, release profile, Rust 1.100.1. The mounted
  test uses disposable PTYs and foreground status fixtures, not a live
  service. It verifies the count, active and blocked sessions and folding.
  A separate test checks the error fallback and pointer transition.
  Contrast, row height, baseline, alignment, drag and existing close
  checks passed. The 102-image Metal run measured p95 15.08 ms Glass
  and 14.86 ms Graphite for the standard 1440 px toggle fixture. This
  does not measure the populated sidebar or establish a speedup.
- Still open: real long worktree names with duplicate leaves, a large
  restored workspace, keyboard-only and mixed-scale
  testing. Worktree
  dialogs and note delivery remain separate from the row changes.

## P05 · Switch sessions without leaving focus mode

[Compare the concept and both implementations](evidence/p05-sessions.jpg).
The P04 capture had one live session. The updated fixture also covers two
**Test suite** terminals on different branches, two Pi foreground fixtures
and an existing shell. Compare the 900 px single-session case to see the
same data. P05 keeps the existing close button and uses the title
**Sessions**, not **Recent sessions**: the order is not an activation log.

![Picker rows, filtered results, empty state and restore control](evidence/p05-sessions.jpg)

- Open **Commands → Switch session…**. Search, keyboard selection and
  confirmation stay with GPUI Kit. The row separates program, session,
  repository, worktree, current marker and Pi state. It shares glyphs
  with the sidebar. Only visible slots build rich content. The full row
  label remains on the keyboard-accessible option.
- Filter by branch, move down, then cancel. Selection alone does not
  change checkout or send input to the shell. Confirm checks membership
  again after a dirty-document decision. A moved target is rejected.
- The 32 px bar exposes **Show panels** and ⌘/ in wide macOS focus mode.
  No new shortcut or terminal decoration. Tested with a stacked split,
  the same PTY, restored columns and rows, selection by mouse and a
  focused inspector over a diff. Two real PTYs verified that the first
  key after cancel or confirmation went to the expected child.
- macOS arm64, Rust 1.100.1, release profile, `f3d4ed1` plus P04/P05.
  1,004 regular workspace tests passed, then all eight opt-in tests.
  106 Metal PNGs include four picker states: list, branch, next, empty.
  The test checks the selected pixels, accessible selection and 26 px
  stride. A separate fixture verifies 66 results and wraparound.
- Mean headless filter and layout time for a full all → none → all
  cycle over 32 repetitions: 3.14 ms at 64 rows and 12.81 ms at 1,024.
  These measurements share a test PTY and exclude startup and GPU work.
  Visible row rendering is bounded, but the search still examines the
  full list. No speedup or native frame-rate claim.
- Pending: interactive testing with real Pi and Neovim on this build.
  A synthetic PTY covers status updates while the picker is open.

## P06 · Files, search and Git changes

[Open the comparison](evidence/p06-files.jpg). The previous fixture used
two files; the updated one uses five, including two main.rs files, a
rename and a four-digit addition count. The search fixture uses real
temporary paths and synthetic Git markers. No personal checkout was read.

![Changes at two widths, keyboard search and folder pinning](evidence/p06-files.jpg)

- Files, Changes and Find files retain the 26 px stride. The compact
  results share the same virtual content slots as Sessions. In the first
  capture, Down moved the command selection but left the first row blue.
  The new test samples both row backgrounds. A separate mounted test
  opens the second of two same-name files and checks its text and path.
- A successful current read now owns tree selection. Tests cover Cancel,
  Save, failed open, Retry and superseded reads. Sticky folders use the
  saved preference. Cancel and failed saves leave the mounted tree alone.
- Changes keeps Git order. Duplicate basenames get a directory hint,
  not a second row. Compare 200 and 280 px. The initial +1024 truncation
  at 200 px was corrected. Extreme totals can still truncate; the full
  label includes exact values and both sides of a rename.
- Tree rows share a checkout snapshot. Changes holds indices for offscreen
  results. It still walks the status list to group by directory. Warm
  preparation for 908 tree rows averaged 104 μs on this machine; this
  excludes painting, Git I/O and scanning the filesystem.
- macOS arm64, Rust 1.100.1, release profile on f3d4ed1 plus local work:
  1,010 regular workspace tests, eight opt-in tests and 111 Metal PNGs.
  Full-width Files intentionally retains horizontal scrolling: at 200 px
  a long sibling may push some totals outside the viewport. Check native
  scrolling and keyboard accessibility before closing the interactive pass.

## P07 · Diff, draft and review output

[Reference 05, P06 and P07](evidence/p07-review.jpg) compare the concept,
the earlier single-file fixture and the new two-file comparison. The blue
backdrop is synthetic. The panels are not captures of a user's checkout.

![Review diff, included and excluded notes, draft and busy states](evidence/p07-review.jpg)

- Files keep Git status, glyph, parent and filename. The comparison shows
  per-side totals only when complete. The origin chooser stays in the
  title bar. Previous/next visit loaded notes in saved order, preserving
  the mark. A draft disables the arrows and is never counted as saved.
- The inspector can open the review or explicitly copy Markdown, not
  silently send to the default agent. Both entry points share the output
  guard and saved-version selection. Tests cover changed notes, additions,
  exclusions, busy state, a different checkout and dirty-editor cancellation.
- The first 200 px layout overflowed; Open review is now a named icon.
  Saving a removed-line note initially shifted its center by 16.5 px.
  Adjusted card spacing restored the existing two-pixel tolerance without
  loosening the test. The mounted fixture checks required controls at
  900 × 600 and 1440 × 884, plus separate stacked-panel tests.
- macOS arm64, Rust 1.100.1 release, f3d4ed1 plus local work: 1,013
  regular workspace tests and eight opt-in tests passed. 119 Metal PNGs
  include eight review cases (outdated, saved, draft, busy at two widths).
  The 5,000-row diff fixture averaged 2.38 ms for preparation and render.
  Native focus and accessibility still require separate validation.

## P08 · Document editor, Markdown, images and tables

[Compare references 07 and 08, P07 and P08](evidence/p08-documents.jpg).
The first two rows compare the same synthetic Markdown and CSV cases.
The other crops show narrow panes, not images from a personal project.

![Document controls, centered reading column, table and transparent image fixtures](evidence/p08-documents.jpg)

- The selected reading is explicit. Markdown, SVG and TSV round trips
  preserve source text and transfer keyboard focus. A draft blocks its
  stale preview; Cancel restores the original. A separate temporary CSV
  test saves a draft and verifies the new row count, data and focus.
- The 900 px capture initially showed two very short path fragments.
  The directory now gets at most 30% of the available path label,
  leaving space for the filename. Controls can wrap in a dirty editor.
  The complete path remains available. PNG exposes no Source action.
- Table headers and rows use one layout. Numeric alignment is conservative
  and does not rewrite text. Both sides of comparisons propagate parser
  truncation. Tests cover the exact row cap and one extra record.
- macOS arm64, Rust 1.100.1, release profile, f3d4ed1 plus local work:
  1,020 regular tests and eight opt-in tests passed. The 129 Metal captures
  include ten new document states at 900 × 600 and 1440 × 884. Opening,
  highlighting and rendering 3,000 Rust lines averaged 29.73 ms; redrawing
  the retained editor averaged 0.98 ms. These are headless measurements.
- Remaining checks: live IME, trackpad scrolling and linked images on a
  native desktop.

## P09 · Settings, dialogs, menus and notices

[Reference 06 and 09 vs P08 and P09](evidence/p09-overlays.jpg) ·
[All four settings sections and error cases](evidence/p09-controls.jpg).
The review section shows the unavailable-path fallback because the fixture
does not represent a real registered checkout. The notices and worktree
warnings are synthetic. The capture performs no Git deletion or export.

![Compact dialogs, menus and in-app notices](evidence/p09-overlays.jpg)

- Appearance previews share the keyboard selector and live above the
  three opacity values. The heading and footer stay accessible while the
  section scrolls. A rejected Apply leaves the draft open for correction.
- Worktree dialogs distinguish the repository, branch and directory.
  Cancel remains reachable in the 900 × 600 error case. A dirty checkout
  cannot be deleted merely by opening the dialog or pressing Enter.
- The menus read current destinations on opening. Tests model a terminal
  closing or moving between pointer down and up. Long confirmation text
  and notices scroll independently of their actions.
- Release, macOS arm64, Rust 1.100.1, f3d4ed1 plus local work: 1,025
  regular tests, eight opt-in tests and 163 Metal captures. The 1440 px
  Glass toggle/layout p95 reached 80.92 ms during the combined run.
  Two standalone reruns measured 15.25 and 15.44 ms. Keep the outlier for
  P10; these runs do not establish a cause or native display frame rate.
- Open: native assistive technology, live destructive-flow confirmation
  in a disposable checkout, and packaged OS notification delivery.

## P10 · Runtime performance and stability

**Scope.** Compare `7cc1820` with the local P10 worktree on the same
arm64 Mac, Rust 1.100.1, locked release profile. Both builds ran the
offscreen Metal fixture at 2×. We kept distinct test executables and
alternated the order (before/after, after/before, before/after). The
figures below are medians of three runs, not a single best run.
Panel timings are p95 of 40 click-and-layout samples per run, excluding
PNG encoding and readback. Picker timings are means over 32 all → no
matches → all cycles using synthetic entries sharing one PTY. Tree
measurements use 2,000 warm preparations, not disk reads.

| Operation | Before | P10 |
| --- | ---: | ---: |
| 900 × 600 Graphite toggle | 6.46 ms | 2.34 ms |
| 900 × 600 Glass toggle | 6.47 ms | 2.31 ms |
| 1440 × 884 Graphite toggle | 14.00 ms | 3.22 ms |
| 1440 × 884 Glass toggle | 13.80 ms | 3.03 ms |
| Picker, 64 rows | 3.08 ms | 2.90 ms |
| Picker, 1,024 rows | 12.39 ms | 5.98 ms |
| Files, 908 rows | 103.02 μs | 99.77 μs |

The P09 80.92 ms p95 was not reproduced in paired testing. The cause is
unknown. Record hide, restore and maximum separately on the next noisy run.
A trial of shared numeric formatting increased the 908-row cost to about
114 μs and was dropped. The final tree change reuses existing directory
keys during recursion.

- Terminal placement now streams cells instead of collecting each row.
  Unmarked, one-cell spaces on the default canvas skip shaping. Selection,
  marks, decorations, inverse video, explicit backgrounds and the cursor
  keep their paint paths. The visible accessibility text and offset map
  are built from the same snapshot when requested.
- A new CPU redraw probe ran three times with and without the terminal
  changes on the same 133 × 36 grid. Each number is the median of three
  2,000-frame means: sparse 1.223 → 0.055 ms; populated 0.932 → 0.153 ms.
  The baseline here includes the probe and other P10 changes. This does
  not measure input latency, GPU presentation, native FPS or idle CPU.
- An unchanged query reuses the session selector's installed command
  model. New queries rebuild it; target checks still run on confirmation.
  Diff headers share one snapshot per mounted viewer and recheck paths,
  status and counts independently of patch revisions. Validation is still
  linear. The 5,000-row fixture measured 2.24 ms preparing versus 1.48 ms
  redrawing the retained diff. Reopening and highlighting the 3,000-line
  editor took 28.54 ms versus 0.95 ms for a retained redraw.
- 163 Metal screenshot pairs: 158 identical RGB images. Five differences
  were confined to the generated temporary directory suffix in the sidebar
  (verified by comparing the bounding boxes and viewing the differing text).
  The terminal and focus fixtures did not change visually.
- 1,029 regular tests and nine opt-in tests passed. The full opt-in process
  took 109.83 s and peaked at 432 MiB RSS, including synthetic fixtures and
  GPU readbacks. Ten more runs each exercised 24 PTYs in four waves and
  checked input isolation under a 2,048-line burst behind Commands. This
  is not a long-session soak or a measurement of the interactive process.
- Script suite: 52 passed, two skipped. OSV checked 911 packages with
  seven informational advisories, no exceptions. No remote CI run was
  dispatched. The Bash runner regression test uses a stub for both
  argument lists and failure propagation; the real release runner passed.

Reproduce with the same build directory or separate per-revision targets:

```sh
rustup run 1.100.1 cargo test --release --locked --target-dir target/glass-lab -p muster --lib -- --ignored --nocapture --test-threads=1
node --test scripts/perf-native.test.mjs
```

## P11 · macOS preflight without desktop permissions

**Partial, not native acceptance.** macOS arm64, Rust 1.100.1, release
profile, `7cc1820` plus P10 and P11 changes. The workspace suite passed
1,032 regular tests, nine opt-in tests and three lab example tests.
Clippy and fmt passed. Node checks: 52 passed, two skipped. OSV: seven
informational advisories for 911 queried versions. No new dependency.

| Area | Verified locally | Still to verify |
| --- | --- | --- |
| A00/A02 | A new Dev process restored the selected checkout, stacked divider and maximized geometry while Standard remained locked. Invalid window geometry now reports its path without overwriting the bad file. | Window placement after a real quit and relaunch, cold launch and mixed-monitor transitions. |
| A03/A04/A12 | Late accessibility activation exposed the terminal and Unicode text; the same PTY, grid and first key survived simulated scale 1 → 2 → 1. Output produced while hidden reached the accessibility tree after restoration. | Fullscreen, sleep/wake, native keyboard and IME. |
| A10/A12 | Published control names, visible panels, selected segment and expanded state were checked. Settings file errors survive keyboard editing and Reset until Apply retries. | Native keyboard traversal, OS accessibility changes and screen-reader announcements. |
| A11 | The Metal regression suite passed with automatic disposal of temporary captures. The local bundle's strict signature check passed; its executable UUID matches the release binary. | No native bundle launch, notification delivery, idle CPU/RSS or long interactive soak in this pass. |

Use [the permission checklist](11-validation.md#macos-checks-without-desktop-automation).
No personal workspace or desktop capture was used. Linux remains P12.

### P11 follow-up · scrolling, focus and large workspaces

- A05: reproduced Escape during a picker's first frame taking focus back
  from the terminal after dismissal. The queued focus action now checks
  the live dialog identity, as does scan completion. The mounted regression
  fails without the guard. It cancels Find files and Switch session twice
  each and checks the next key at the PTY.
- A06: repeated two-axis scrolling in a loaded, expanded tree preserved
  directory, Git, diff and document request generations. This is evidence
  against new app-level requests, not a system-wide I/O trace.
- A11: the sidebar computes selection once, reuses the active checkout's
  items, passes named row state and counts included notes by borrowed path.
  Grouping 1,024 notes across 512 paths took approximately 790 µs before
  and 41 µs after (medians of three paired release runs). First-included
  order and per-worktree counts are tested.
- The 32 × 8 synthetic-session probe still takes roughly 31 ms per
  expanded redraw versus 2.5 ms folded. The rows share one PTY; this
  measures layout rather than 256 active shells. Whole-panel improvement
  was not established. Prioritize visible-row construction, with drag,
  keyboard traversal and accessibility checks, before adding caches.
- Local release recheck on 7cc1820 plus changes: 1,035 regular workspace
  tests, 10 opt-in tests and three example tests passed. No real desktop
  interaction or notification permission check. The new executable was
  kept, but the prior ad hoc bundle was not rebuilt in this follow-up.

### P11 · Sidebar redraw follow-up

The previous result above is the baseline. A fresh A/B run used the
same optimized macOS arm64 test profile, 32 worktrees and 256 synthetic
session entries backed by a single PTY. Each observation is the median
of five 40-frame means, alternating the order of the two executables.
The expanded case went from **30.52 ms to 17.64 ms** (42% less time).
The folded case went from 2.45 to 2.52 ms. These timings cover forced
headless redraws, not display frames, 256 separate shells or VoiceOver.

- Use the current prepaint clip for noninteractive session content.
  Keep the row, activation and close controls, focus, drag geometry and
  rename fields mounted. Do not skip descendants while accessibility is
  active. The base controls share the same pointer and activation policy.
- The first control change broke Escape focus restoration after a
  busy-close confirmation. Restoring pointer-down behavior fixed the
  existing test without changing the assertion. A new test scrolls a
  258-row checkout end to end, checks selection and PTY identity, then
  activates accessibility and counts all 258 select and 258 close buttons.
- Of 163 paired offscreen RGB captures, 158 matched exactly. The other
  five differed only at the generated temporary directory suffix.
  1,036 regular workspace tests, ten opt-in tests, three example tests,
  workspace Clippy, formatting and the application build passed.
- Remaining work: manually check free scrolling and keyboard traversal,
  dragging and canceling close in a large live window. Profile before
  attempting full virtualization: hidden rows still register controls.
  The local standalone executable was updated; no package was published.

### P11 · Maintenance checkpoint after 6512137

- [Panel layout](../../app/src/app/panels.rs) owns the three resizable
  groups, sizing, and panel focus transitions. The inspector and saved
  widths use the same slot rules. Hidden or stacked panels do not overwrite
  the independent side width. Tests compare the bounds to the storage contract.
- Git reads and document saves get the repository and checkout from one
  navigation lookup. Durable and uncertain publication update the same
  document baseline. Only the durable path may complete queued navigation.
- Terminal drag feedback resolves the target row once per checkout, outside
  the session loop. Tests cover stationary pointers, moving in either
  direction, retaining the PTY, and stale or invalid slots.
- Release on arm64 macOS, Rust 1.100.1: 1,038 regular tests, ten opt-in
  tests, three example tests, fmt and Clippy passed. The paired Metal run
  covers the panel extraction and final integration, not the initial
  subagent edits in isolation: 158 of 163 images matched exactly; five
  differed in the temporary folder label. Native interaction remains open.
- Manual check: change panel widths, stack and restore Files, drag a
  terminal above and below a sibling, then cancel a dirty-file prompt.
  Check that the file, keyboard focus and running process are retained.

### Terminal lifecycle and recovery

Local P11 run on macOS arm64, Rust 1.100.1, `6512137` plus the
maintenance and lifecycle edits. The standalone Release executable was
rebuilt, not published or installed.

- [PTY](../../core/src/pty/mod.rs): closing before first layout releases the
  pending slave so the reader gets EOF. Closing during creation waits for
  the spawn to publish its child and IDs. Existing process-group ownership
  checks, foreground termination policy and busy-close prompts stay in place.
- [Runtime](../../app/src/terminal/session.rs): the first lazy launch result
  is shared by input, layout and resize. A failing executable previously
  appeared to succeed on a second resize. A fresh session can still start.
  When an owner shuts down its own backend, retained views no longer leave
  polling, writing or wake delivery alive. An owner sharing a backend still
  closes only its sessions. Repeated identical status failures do not request
  repeated repaints; failure and recovery each wake the consumer.
- Verified: 1,045 regular workspace tests, 11 opt-in tests, three example
  tests, fmt and release Clippy passed. Repeated the close, shutdown,
  status recovery and failed-launch group 20 times. Eight separate
  start-vs-close trials check reader EOF and child cleanup.
  Tests cover owned shells and foreground groups, not intentionally detached
  descendants or every operating-system failure.
- [Idle probe](../../app/src/perf.rs): six real local PTYs, one second of
  warm-up and ten seconds quiet. No output counter changes, new coalesced
  wakes or pending wake tokens. The isolated test process took 11.14 s
  wall, 0.08 s user and 0.15 s system with peak RSS about 40 MiB. This
  includes startup and shutdown; it is not an interactive CPU or memory
  measurement.

Reproduce on a test host with a limited number of parallel PTYs:

```sh
rustup run 1.100.1 cargo test --locked --release -p muster --lib --target-dir target/glass-lab perf_quiet_terminal_workers -- --ignored --nocapture --test-threads=1
```

**Manual follow-up:** in an isolated Dev profile start two disposable
terminals. Cancel a busy-close prompt with Escape and type in the original
session. Then exit the child normally, close its terminal and confirm the
other still accepts input. Test quit/relaunch and sleep/wake separately.
The user can perform these without granting automation permissions.

### P07b · Diff comments and source selection

The [marker lane](../../app/src/diff/comment_lane.rs) uses the toolkit's
public gutter and decoration APIs. One row-height of fixed width buys a
dedicated drag target. Move the handles there; the four individual steps
sit by the range label so a single line never has four tiny hit targets.
The [source rules](../../app/src/review/range.rs) validate the current
comparison and excerpt separately from text selection.

Local macOS arm64 Release, Rust 1.100.1, `6512137` plus P11 and P07b.
Passed: 1,051 regular workspace tests, 11 opt-in and three lab tests,
formatting, locked workspace Clippy and the standalone Release build.
The [comparison and remaining checks](14-diff-ux.md#verification) cover
synthetic data, not desktop input or the installed application.

### P07c · Diff polish and performance

**Implemented.** Hover reveals + without moving the code. Both handles stay
visible. Dragging previews the side and range in the toolbar and updates
the draft label. Clicking + below a draft extends the end. Previous and
Next now identify the current saved card independently of the line mark.
The pinned header separates from the patch without covering a drop target.

**Visually compared.** [P07b and P07c](evidence/p07c-diff-polish.jpg) use the
same 900 × 600 draft and data. The [capture fixture](../../app/src/workspace_visual_tests.rs)
also covers 1440 × 884 at 2×, Glass on blue, white and black, and Graphite.
The saved card, focused draft and outdated state have distinct labels,
icons and borders. The drag check compares source bounds before and during
the gesture, including at the narrow size.

**Interaction verified in mounted tests.** [Coverage](../../app/src/inspector_tests.rs)
includes Home/End, wheel scrolling well past the initial markers, jumps
within 2,000 lines, stationary edge scroll under the sticky header, release
on the header, a 620-deletion/650-addition replacement, invalid targets,
Escape during resize and navigation without replacing the saved mark.
The editor retains its text, focus and caret. Source copy stays independent.

**Performance.** [The marker lane](../../app/src/diff/comment_lane.rs)
indexes source numbers at parse time. Previously each render built a
marker for every loaded row. It now supplies a bounded window per side
plus overscan. Fold changes are batched. [Range lookup](../../app/src/review/range.rs)
uses sorted row indices per side. No toolkit patch or new dependency.

| Release fixture | P07b retained render | P07c retained render | Change |
| --- | ---: | ---: | ---: |
| 1 file, 100 rows | 2.256 ms | 2.272 ms | +0.7% |
| 1 file, 1,000 rows | 2.467 ms | 2.285 ms | −7.4% |
| 1 file, 5,000 rows | 3.330 ms | 2.287 ms | −31.3% |
| 48 files, 3,840 rows | 3.287 ms | 2.376 ms | −27.7% |

Local macOS arm64, Rust 1.100.1, `6512137` plus P11/P07b before and the
P07c worktree after. [Headless benchmark](../../app/src/perf.rs):
2,000 iterations per case, one before and one final run. The 5,000-row
prepare-and-render case went from 3.967 to 2.973 ms. These are fixture
averages, not native latency or a guarantee for every file.

```sh
rustup run 1.100.1 cargo test --locked --release --target-dir target/glass-lab -p muster --lib -- --ignored --test-threads=1 --nocapture perf_large_diff_through_app_state capture_workspace_surfaces
```

**Checks passed.** 1,054 regular workspace tests, 11 opt-in and three lab
tests. Formatting, locked release Clippy across all targets with warnings
denied, standalone Release build and strict signature verification passed.
No installation or publication.

**Pending.** In an [isolated macOS profile](00-isolation.md), try fast
trackpad scroll, both drag edges, switching apps mid-drag, keyboard focus
on return and contrast over live backgrounds. The review below covers the
mounted app, not these desktop checks.

## P11b · Cross-screen review

**Implemented and visually compared.** [Workspace before and after](evidence/p11b-workspace.jpg) · [Dialogs before and after](evidence/p11b-dialogs.jpg).
The 900 × 600 crops use the same synthetic data and 2× scale. The before
run adds missing test scenes to the P07c worktree without changing its UI.

| Surface | Finding and result |
| --- | --- |
| First launch, opening, empty terminal | The empty inspector left a transparent strip and the sidebar cut off its instructions. The [panel layout](../../app/src/app/panels.rs) omits the slot until a usable checkout exists. The center shows a single primary action with its shortcut. The busy action stays disabled. |
| Sidebar, session switcher and focus mode | A short filename could lose its extension while a review count disappeared into the ellipsis. The [sidebar](../../app/src/sidebar.rs) now reserves space for the state, favors the filename and keeps the full accessible label. Checked folded and expanded workspaces, rename cancellation, menus, status words and the return from focus mode. |
| Files, Changes and review list | A wide sibling pushed every row's Git counts off screen. [Rows](../../app/src/inspector.rs) now size independently while a spacer keeps the full horizontal extent. Below 260 px the narrower gaps also apply to sticky ancestors. A stack shorter than 220 px shows directories inline and combines the Notes toggle with the summary. At 120 px, All changes, one file and access to notes fit together. Opening Notes scrolls them into view. |
| Commands, Sessions and Find files | Commands cut through an action. The [pickers](../../app/src/command_palette.rs) use compact rows and a shared keyboard footer. Commands show real bindings, matches and the active result. Empty results keep Cancel but offer no Enter action. |
| Editor, syntax chooser, Markdown, tables and images | [Long paths](../../app/src/document.rs) retain the filename and extension. The language menu now fits eight complete rows, prompts for a search and reports no matches. Checked Save/Discard cancellation, Markdown, TSV, transparent PNG and SVG. No changes to syntax colors, data parsing or image rendering. |
| Diff and review | Rechecked the P07c composer, handles, origin menu, navigation, outdated and busy states. The [delete dialog](../../app/src/review.rs) identifies the file, side and range. The send dialog distinguishes now from next turn. Only Cancel was exercised on the synthetic delivery choice. |
| Settings, worktrees and other dialogs | [Settings](../../app/src/settings.rs) wraps export-folder errors and lists range shortcuts. Inline dialogs dim the workspace. [Worktree removal](../../app/src/worktree_dialog.rs) highlights uncommitted files and unmerged commits; acknowledgements and deletion checks are unchanged. Checked directory fallback, pending errors, menu placement, confirmations and notices. |

**Checks.** macOS arm64, Rust 1.100.1 Release, `6512137` plus the local
P11, P07b/c and P11b changes. The [gallery](../../app/src/workspace_visual_tests.rs)
grew from 227 to 275 PNGs. All decoded: 139 at 900 × 600 and 136 at
1440 × 884, rendered at 2×. Compared representative crops across Graphite
and Glass on white, black and blue. Not every scene has every variant.

- Mounted checks covered command navigation and filtering, no-match and
  Escape states, narrow tree counts, horizontal reach, the 120 px stack,
  review context, dialog cancellation and bounds. The fixtures did not
  delete a worktree or send a review.
- Passed 1,055 regular workspace tests, 11 opt-in tests, three lab tests,
  formatting, locked Release Clippy with warnings denied and the standalone
  Release build. Verified the local executable's signature. No installation,
  release or publication. The 5,000-row retained diff averaged 2.293 ms
  in this run (P07c: 2.287 ms); this is a headless fixture, not frame latency.

**Pending on macOS.** Use the [isolated Dev profile](00-isolation.md). Check
the system folder picker, real window controls and menus,
keyboard focus, Reduce Transparency, mixed-scale displays, panel resizing,
fast trackpad scrolling, busy close, sleep/wake and relaunch. Check host
permissions, notifications and manual Markdown export separately. Fix
any issues found here before starting P12. No Linux work in this pass.

## Post-P07l · Release measurements

macOS arm64, Rust 1.100.1, locked Release profile. On `4b52381`, one run of the [headless probes](../../app/src/perf.rs) measured the following. Session entries share one PTY. The figures are CPU and layout times, not native frame latency.

| Workload | Mean |
| --- | ---: |
| 32 worktrees × 8 synthetic sessions, expanded / folded | 19.16 / 2.62 ms |
| Picker, all → none → all, 64 / 1,024 entries | 3.16 / 7.24 ms |
| Files, 908 rows, warm widths | 100 µs |

A complete single hunk already covers both snapshots. Skipping construction of a throwaway context patch reduced preparation plus render for the 5,000-row fixture from **3.504 to 3.306 ms** (5.6%). Retained redraw was effectively unchanged (2.449 vs 2.453 ms). These are medians of three 2,000-iteration means per build, ordered A/B, B/A, A/B. The regression test also checks that a hunk starting at line one with trailing unchanged lines still expands.

### Sidebar follow-up · 256 sessions

The [row](../../app/src/sidebar.rs) reserves its own close slot instead of creating a second layout container. Close glyphs use the same frame-local clipping as labels. The buttons themselves remain mounted; accessibility traversal keeps real descendants. The [long-checkout test](../../app/src/sidebar_tests.rs) checks the 20 px target, non-overlapping label, offscreen control and first-frame jump.

On the same headless Release fixture, expanded redraw fell from **19.196 to 17.837 ms** (7.1%). The folded control went from **2.625 to 2.686 ms** (+0.061 ms); folded groups do not construct session rows. These are medians of six 40-frame means per build, alternating ABBA three times, A = `b077672`, B = this change. This does not establish a native frame rate. Check hover, keyboard traversal and dragging on macOS before P12.

### Files and session picker follow-up

The [Files tree](../../app/src/inspector.rs) now formats signed counts once per Git status response. Width measurement and drawing share the same labels. The index holds the formatted labels until the next response, so this moves work out of redraw rather than making Git reads faster.

On the same macOS arm64 Release setup, the medians of ten 2,000-iteration warm preparation means per build (ABBA × 5, A = `1fb90c8`) were:

| Tree | Before | After |
| --- | ---: | ---: |
| 74 rows | 9.61 µs | 8.58 µs |
| 908 rows | 99.61 µs | 83.52 µs |

The [session picker](../../app/src/command_palette/sessions.rs) stayed unchanged. Reusing the previous query's matches and, separately, reusing command items did not consistently improve the 64- and 1,024-session all → none → all layout probe. Neither experiment shipped. Profile command measurement separately before reconsidering caching.

### Resource lifecycle follow-up

On macOS arm64, Rust 1.100.1, local changes over `1bcaf91`, two regressions reproduced before the fix: checkout removal retained directory listings and closing a CSV diff retained the parsed comparison. Removal now drops the checkout's inspector caches, queued diff reads, stale tokens and expanded rows. Closing the owning view releases its comparison and grid. Switching views is not removal. A second checkout with identical relative paths retains its state.

Five independent Release runs of seven targeted checks passed (35/35): terminal shutdown races, worker release, input after close, inactive drafts under cache pressure, checkout removal, queued read invalidation and CSV comparison release. The CSV check verifies the comparison no longer has a strong reference.

In a separate headless Release run, six idle PTYs recorded zero pending wakes and unchanged output/wake counters for 10 seconds. The test process reported 13,615,104 bytes peak RSS and 0.204 s CPU including startup and shutdown. This is not a desktop memory measurement or a long-running leak test. Native soak, sleep/wake and display changes remain for the macOS pass before Linux.

### Save all and recovery follow-up

On macOS arm64, Rust 1.100.1, the mounted test reproduced a race on `aba6119`: an edit made after Save all but before a background write completed went to disk without confirmation. The active buffer is now compared with its confirmed snapshot before saving. The test checks that Cancel retains the later edit and does not close the window.

A second test moves a file before a three-file batch. The first successful write stays on disk, the missing file is not recreated, and later drafts survive. After restoring the original file, Save writes its draft without changing the other editor. These are isolated filesystem and headless UI checks, not native acceptance.

### Keyboard and focus follow-up

Mounted tests reproduced three failures on `d56bbd3`: the terminal focus shortcut could discard a dirty editor or focus a hidden shell, and a retained review draft could block Commands outside the composer. Only unmodified Escape in the focused editor now discards edits. The terminal shortcut and palette use the same visibility rule. Folded drafts and drafts outside the current diff no longer block Commands.

Headless checks on macOS arm64 cover keyboard traversal to an edited row, accessible labels for the row and close action, the save modifiers, Escape and focus restoration in a document and diff, and resuming the same note. Physical keyboard traversal and system shortcut conflicts still need the native macOS pass before Linux.

### Workspace restoration follow-up

On macOS arm64, Rust 1.100.1, a regression test on `d667a5c` reproduced an empty selection when Git recognized an archived launch directory but the saved checkout was unavailable. Home now takes over if neither selection succeeds. A valid persisted worktree still wins. No stored shape changed.

Temporary-profile tests cover the last queued write at shutdown, panel sizes and layout, root order, a missing directory, an archived launch and a real linked worktree. They run the startup loader without reviving shell processes. A native quit and relaunch with real display geometry remains part of the macOS checks before Linux.

### Terminal exit follow-up

On macOS arm64, Rust 1.100.1, mounted tests on `82f7a4a` reproduced keyboard focus moving from the editor and the command palette to a shell during asynchronous cleanup. Recheck focus ownership when cleanup completes. The visible shell still hands input to its sibling when it exits. Three serial passes of the five focused tests succeeded. Separate PTY checks cover subsequent sessions, foreground process groups, reaper retry and shutdown. These checks use isolated shells, not a sleep/wake cycle.

Keep existing native accessibility behavior. No dedicated VoiceOver integration or acceptance step is planned.

### Live Pi status in the session picker

The [mounted PTY test](../../app/src/sidebar_tests.rs) reproduced a stale Working badge on `6447306` after the collapsed worktree already reported Blocked. The [picker](../../app/src/command_palette/sessions.rs) now consumes the existing visible-window status sample. It updates labels and badges without another timer, independent PTY reads or a query reset. A filtered two-result test checks Working, Done, Failed, idle, Blocked and loss of foreground verification, then confirms the originally highlighted session. Native interaction with a live agent remains unverified.

### Worktree recovery follow-up

On macOS arm64, Rust 1.100.1, two mounted tests reproduced inaccessible drafts on `2d4e7c9`. The first moves a temporary linked worktree outside Muster, refreshes discovery and resumes a background editor. A fresh file cannot open and Save does not recreate the missing directory. Restoring the worktree lets Save retry against the original baseline. The second checks that Remove checkout refuses to hide an edited document until explicit discard, then returns to the primary checkout without pruning Git. This is window-local recovery, not persistence across crashes.

### Quick Find follow-up

Mounted tests on `5e73dd4` reproduced a pending result selecting its old worktree after a formatter finished. [Quick Find](../../app/src/command_palette/files.rs) now rechecks the active source, canonical root and nested checkout boundaries after the wait. Matching names in two worktrees cannot redirect the read. Additional tests cover cancellation during scanning, a fresh scan and narrowing past the 100 displayed results.

On macOS arm64, Rust 1.100.1, the [Release probe](../../core/src/files/quick_find.rs) filtered a synthetic 100,000-path catalog. A slash cannot match a basename, so the search can stop at the 101st path match. For `src/`, the median fell from 4.756 ms to 2.687 µs. A last-path query was effectively unchanged (1.025 vs 1.031 ms), as was a miss (1.974 vs 1.978 ms). Six 100-query means per build, ABBA × 3. This measures filtering only, not directory scanning, rendering or input latency.

### Preferences conflict follow-up

On macOS arm64, Rust 1.100.1, mounted tests reproduced two lost updates on `288039e`: applying after an external edit and applying a fallback draft over a repaired file. Settings now checks the original bytes before writing and again before rename. On conflict it keeps the draft and live appearance intact; cancel and reopen to use the latest file. Temporary-file tests cover missing, empty, removed and externally modified settings, including an unknown field that does not affect the parsed values. No new settings keys or migrations.

### Markdown review export follow-up

On macOS arm64, Rust 1.100.1, a blank line lost its side and line number
in the Markdown source block on `7f7da83`. The [renderer tests](../../core/src/review.rs)
cover individual and full reviews on both sides of the diff. The
[mounted export test](../../app/src/inspector_tests.rs) blocks the output
directory with a regular file in a temporary checkout. The failed save
leaves both notes and the blocking file intact. After retry, the exported
body matches the test clipboard, including the indented replacement,
trailing spaces, blank line and embedded backticks. The test does not
simulate a directory sync error after publication.

### Terminal images, links and document media

- `4e5ba91`: screen and scrollback clearing clip opposite portions of a straddling image. Rejected chunked transfers relinquish their buffer immediately. Terminal graphics and atlas tests cover both.
- `709c46d`: URL and path hit tests retain paired punctuation inside a target without extending into the sentence. Tests include IPv6, nested parentheses and file locations.
- [Markdown media](../../app/src/document/media.rs): switching away releases encoded images and expires misses, even if the editor stays parked. A late worker keeps its slot until it returns but cannot publish stale bytes. Saving replaces the old set of linked pictures. [Mounted tests](../../app/src/inspector_tests.rs) use local fixtures only.

Interactive macOS review and Linux remain pending. No external URL or system viewer was launched by these tests.

### Tables, syntax and panel resizing

- `f18221d`: delimiter sampling respects quoted multiline fields. A final quoted empty record survives preview limits and table diffs. Parsing counts the rest of the source without allocating discarded rows.
- `9bce2df`: automatic grammar detection now covers JSON5, Less and MKD using existing grammars. Explicit plain text remains plain and formatter selection preserves each dialect.
- A 2,280 px high headless window reproduced a blank region past the 64-row Files batch. The tree now extends that batch with the viewport. Mounted tests check scrolling, hiding and restoring the panel without a reread and stacked panel bounds through resizes up to 2,560 px high.

No manual visual assessment or Linux work in this pass.

### Clipboard, display scale and repeated-session follow-up

- `9731563`: terminal paste normalizes into the final write buffer. Tests cover mixed newlines, Unicode and selection across a soft wrap. A mounted diff → editor → clipboard round trip preserves indentation, blank lines and the final selected newline without writing the file.
- `945ff67`: the interface size now drives the toolkit's rem scale on restart. Headless tests exercise 11, 14 and 20 px UI settings and display scales 1, 1.25, 1.5 and 2. The terminal keeps its grid and the editor its independent font. Physical monitor changes remain unverified.
- On `945ff67`, the first turnover cycle retained a closed editor through a stale focused-input registration. Closing now clears that registration. The regular suite checks a focused editor with no shell. The serial `soak_session_and_document_turnover` probe opens and closes 100 files and 100 real PTYs in one isolated test window, checking editor, media and shell release every cycle. Both debug and Release passed.

macOS arm64, Rust 1.100.1: the combined Release turnover and idle probes finished in 81.53 s, with 35,291,136 bytes peak RSS and 17.72 s CPU reported for the test run including startup and teardown. Six idle terminals had zero pending wakes and unchanged output counters over 10 seconds. This is a finite lifecycle check, not a leak guarantee or a multi-hour desktop measurement. The interactive macOS pass and Linux remain pending.

### MR review corrections

- `8df7562`: a terminal dropped after a file now lands below it. Tests cover the mounted marker and pending shell positions.
- `5a3fb6b`: mixed URL delimiters no longer drop a matching closer when another kind is unbalanced.
- Review ranges now compare every captured line. A missing or changed excerpt blocks suggestions, not prose edits. After export an open edit can save a new outdated note without reviving the completed ID.
- Only automatic suggestion text follows the range. Moving a handle across a range that happens to equal edited text no longer replaces that text.
- Worktree reservation and final validation protect open and folded drafts. A missing registration asks before dropping its draft. The tests use temporary worktrees and a test clipboard.

Native confirmation and Linux remain pending.

### Second MR review

- Copy and Save revalidate unopened files against the selected Git origin. A staged comparison test changes the index and restores only the disk contents. Old notes stay pending, and an empty export leaves the clipboard alone.
- Commands → Discard review draft… is available even when the original patch disappears. Tests cover cancellation, a changed draft, a missing primary checkout and separate consent for removal.
- Mixed sidebar drops distinguish both edges of a terminal. URL trimming recognizes outer braces.

## Technical debt and order of work

| Priority | Evidence | Next change and regression check |
| --- | --- | --- |
| Data correctness · P06 | [Files](../../app/src/inspector.rs) selects after the current read succeeds. | Keep the new regressions. Verify terminal links and checkout changes interactively. |
| Preference correctness · P06 | [Settings](../../app/src/settings.rs) applies `tree_sticky_scroll` at startup and after saving. | Keep the deep-scroll, focus and failure tests. |
| CI reliability · P10 | [Prior failure](https://github.com/MaraniMatias/Muster/actions/runs/49703791027): Bash 3.2 treated an empty profile argument array as unset. The [runner](../../scripts/perf-native.sh) now includes the harness separator in both profiles. | Check the next macOS CI run. The [regression test](../../scripts/perf-native.test.mjs) is part of CI and local release checks. |
| P03–P04 | [Sidebar](../../app/src/sidebar.rs) builds expanded rows and action closures on render. | [Session row follow-up](#sidebar-follow-up--256-sessions) reduced redraw cost. Profile large real trees before introducing caches or virtualizing controls. Preserve drag regions, active-item reveal, focus and the pinned footer. |
| P05–P06 | [Session results](../../app/src/command_palette/sessions.rs) and the [tree](../../app/src/inspector.rs) still prepare data beyond visible controls. | Measure filter churn, repeated folder walks, width cache growth and repaint costs. Preserve normalized search, current-owner validation, fixed scroll stride and late async-result rejection. |
| P07–P09 | Review actions and presentation, document lifecycle and settings layout span large modules. | Extract reusable presentation only at a verified second use. Keep one authority for dirty navigation, draft and export state. Audit empty, loading, no-result, denied, stale, recovery, disabled, drag and hover states for each surface. |
| P10 | The short PTY test and headless timings do not measure interactive memory or foreground latency. | Profile real idle and active CPU, memory, long-session growth, large document open vs retained redraw and Glass vs Graphite. Review dependency warnings and duplicate code independently of visual acceptance. |
| P11 | The synthetic scenes cannot establish native parity. | Recheck the whole macOS workflow in an isolated profile. Include menus, context actions, accessibility, full screen, mixed scale, recovery, package launch and notifications. |
| P12 | No native Linux observation. | Run [the Linux checklist](11-validation.md#linux-native-checks) last. Treat distribution as a separate decision. |

## Evidence for each subsequent change

Start in this worktree. Run the [isolated capture](12-decisions.md) before and after, using the same fixture, dimensions, panel state, theme and scale. Preserve a cropped comparison and list deliberate differences. Include a failing or narrow case, focus/keyboard result, performance evidence when relevant, revision and test scope. Report **implemented**, **visually compared**, **interaction verified** and **pending** separately. Do not infer acceptance from test counts or publish private screenshots.
