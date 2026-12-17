# Compact migration · P01 audit and P02 design system

[Guide](README.md) · [Concept gallery](10-gallery.md) · [Product behavior](../product.md) · [Acceptance cases](11-validation.md)

**Baseline: `923e809` in `feat/muster-glass`.** The first pass established native materials and working interactions. It did not establish visual parity. The second pass prioritizes the macOS workflow: identify a waiting session, switch to it, inspect files, compose a review and return to the same terminal. Linux comes last. The G-series reports remain historical evidence, not a completion checklist for this pass.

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

## Technical debt and order of work

| Priority | Evidence | Next change and regression check |
| --- | --- | --- |
| Data correctness | [Files](../../app/src/inspector.rs) records `selected_file` before the document decision. | Reproduce Cancel and failed reads. Update selection only at an accepted destination; verify tree clicks, search, terminal links and checkout changes. Do not discard a dirty draft or change its badge on Cancel. |
| Preference correctness | [Settings](../../app/src/settings.rs) saves `tree_sticky_scroll`; the tree calculates `sticky_ancestors` without consulting it. | Wire the saved value to startup and successful Apply. Check enable, disable, cancel, failed save, deep scrolling and focus. |
| CI reliability | [Prior checks run](https://github.com/MaraniMatias/Muster/actions/runs/49703791027) stopped at the empty profile argument expansion in [perf-native.sh](../../scripts/perf-native.sh). | Reproduce both profiles with the runner's shell. Preserve strict mode, locked graph and failure propagation. This is not a timing regression. |
| P03–P04 | [Sidebar](../../app/src/sidebar.rs) builds expanded rows and action closures on render. | Profile large real trees before adding caches. Split expensive construction from interaction handling only where measured. Preserve drag regions, active-item reveal, focus and the pinned footer. |
| P05–P06 | [Session results](../../app/src/command_palette/sessions.rs) and the [tree](../../app/src/inspector.rs) still prepare data beyond visible controls. | Measure filter churn, repeated folder walks, width cache growth and repaint costs. Preserve normalized search, current-owner validation, fixed scroll stride and late async-result rejection. |
| P07–P09 | Review actions and presentation, document lifecycle and settings layout span large modules. | Extract reusable presentation only at a verified second use. Keep one authority for dirty navigation, draft and delivery state. Audit empty, loading, no-result, denied, stale, recovery, disabled, drag and hover states for each surface. |
| P10 | The short PTY test and headless timings do not measure interactive memory or foreground latency. | Profile real idle and active CPU, memory, long-session growth, large document open vs retained redraw and Glass vs Graphite. Review dependency warnings and duplicate code independently of visual acceptance. |
| P11 | The synthetic scenes cannot establish native parity. | Recheck the whole macOS workflow in an isolated profile. Include menus, context actions, accessibility, full screen, mixed scale, recovery, package launch and notifications. |
| P12 | No native Linux observation. | Run [the Linux checklist](11-validation.md#linux-native-checks) last. Treat distribution as a separate decision. |

## Evidence for each subsequent change

Start in this worktree. Run the [isolated capture](12-decisions.md) before and after, using the same fixture, dimensions, panel state, theme and scale. Preserve a cropped comparison and list deliberate differences. Include a failing or narrow case, focus/keyboard result, performance evidence when relevant, revision and test scope. Report **implemented**, **visually compared**, **interaction verified** and **pending** separately. Do not infer acceptance from test counts or publish private screenshots.
