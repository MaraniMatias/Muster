# 01 · Implementation sequence

[Guide](README.md) · [Architecture](02-architecture.md) · [Acceptance suite](11-validation.md)

Each row is a separately reviewable change, not a commitment to ship. Record status in the [handoff](12-decisions.md). This is the original sequence. See the [macOS candidate assessment](12-decisions.md#macos-candidate) for the current G10 decision and remaining platform checks. Each slice includes its own tests, relevant contract updates and both a happy path and a failure path. Do not bundle toolkit changes with UX changes.

```text
G00 baseline ── G01 Mac feasibility ──────────────────┐
  └──────────── G02 opaque foundations ──────────────┴─ G03 Mac material
                  ├─ G04 navigation ── G05 Pi and PTY ── G06 switcher
                  ├─ G07 files and readers ───────────── G08 review
                  └─ G09 preferences and dialogs (after G04; material choices require G03)
G10 parity and release-readiness review follows every accepted slice.
```

## G00 · Establish a reproducible baseline

- Follow [isolation](00-isolation.md). Record original panel positions, input destinations, terminal columns/rows, launch and resize behavior, profile paths, and current tests. Use fixtures F1–F5.
- Collect the same working set on macOS first, then Linux. Keep representative screenshots of current behavior separate from the mockups. Exercise the current Commands → Find files and the title-bar origin chooser before planning new controls.
- **Exit:** A00, A02, A04 and A08 have baseline observations or explicit platform blockers. Capture Linux shortcut collisions as findings, not as regressions introduced by Glass.

## G01 · Prove macOS compositing before building around it

- Follow [the layer investigation](03-materials.md) with a minimal, reversible lab-only surface experiment. Establish whether supported GPUI seams can reveal real background blur across the entire root chain. Verify accessibility detection and restoration. No preference serialization or vendor edits.
- **Exit:** record A01 with evidence for both a working and a forced fallback case. If opaque toolkit layers cannot be separated safely, mark D01 blocked and continue G02. Do not ship an almost-transparent terminal or a fake blur to satisfy a screenshot.

## G02 · Establish the fully functional Graphite baseline

- First separate semantic shell roles from content, then consume those roles across the root, title bar, sidebar and inspector. Keep layout and interaction logic unchanged for the first visual comparison. Resolve test assumptions about token aliases before adding radii.
- Apply [density and focus rules](04-design.md) to one shared row/control family at a time. Compare at 900×600 and 1440×884. Preserve toolbar hit zones, tooltip delay, footer and current mouse behavior. Do not recolor terminal snapshots.
- **Exit:** A02, A03 and A12 on opaque Mac and Linux. Compare columns/rows to G00. If an inset crops a terminal cell, remove the inset, not the cell.

## G03 · Enable validated Glass on macOS

- Depends on G01 and G02. Wire one appearance decision to window creation and chrome rendering. Prove contrast on adverse wallpapers, component overlays, multiple windows, inactive state, fullscreen and display changes. Exercise the fallback before exposing a selectable Glass mode.
- **Exit:** A01–A03 and A12. With D01 blocked, the accepted deliverable remains Graphite. No platform version bump. Treat Linux blur as a later independent experiment, never as a prerequisite to Linux usability.

## G04 · Navigation and worktree controls

- Implement [title bar and sidebar](05-navigation.md) using existing actions. Review the narrow-label thresholds before changing name/path allocation. Keep drag ordering and archive protections intact. Add a visible Commands entry, and improve the [worktree preview](09-dialogs.md) independently from Git execution.
- **Exit:** A03, A04 and A09. Move, hide, restore and resize the panels while a draft exists. Header controls stay reachable and do not steal the terminal.

## G05 · Pi visibility and Neovim regression protection

- Apply [terminal rules](06-terminal.md). Add a presentation-only status mapping from trusted Pi state, including the proposed blocked indicator if D03 clears. Preserve current parsing, command lifecycle and neutral cases.
- Establish real input ownership with a PTY recording fixture and with Neovim before proposing binding changes. No shortcut reassignment is bundled with status work.
- **Exit:** A04–A05. No inferred state, duplicate paste, swallowed Escape, shifted mouse report or terminal restart.

## G06 · Quick session switcher

- Extend the existing command surface with a search across live session IDs. Introduce it through Commands before considering a dedicated shortcut. Cover duplicate names, target disappearance and Save/Discard/Cancel before adding session recency.
- **Exit:** A06. Repeated opening and dismissing preserves focus, unsaved text and the previous active session. The filter does not scan a filesystem.

## G07 · Files and readers

- Add one route from the Files header to existing Quick Find. Then refine file rows, document mode controls and data presentation in separate small reviews. Preserve bounded scans, sticky behavior, source buffers, error states, syntax and visible-row cost.
- **Exit:** A07. The same query and selection from Commands and the panel produce the same file under the same source identity. Exercise Markdown, CSV/TSV/PSV, missing files and an external edit.

## G08 · Review and return to Pi

- Preserve the title-bar comparison source. Improve [annotation and review hierarchy](08-review.md), then add a read-only notes projection in Changes, then optional mirrored actions with shared policy. Keep all actions usable without the inspector.
- **Exit:** A08, including stale anchors, excluded notes, failed/uncertain deliveries and an edit racing completion. Confirm user-driven paste in Pi. No direct Pi destination.

## G09 · Preferences and modal polish

- Apply shared overlay styles to existing dialogs. Only after D02 clears, add an appearance preference and preview choices to the existing draft. Ensure keyboard shortcuts remain reachable even where a mock omits a control.
- **Exit:** A09–A10. No writes on open, cancel or corrupt settings. No material flash on restart. If G03 is blocked, defer appearance persistence rather than offering a one-choice selector.

## G10 · Decide what is ready

- Run A00–A12 on the intended revision. Compare macOS 15 and the current supported macOS, Linux Wayland and X11. Recheck Graphite after any platform work. State unavailable configurations explicitly; missing tests are not passes.
- Reconcile [open decisions](12-decisions.md), update canonical docs only for implemented behavior, inventory changes and report exclusions. Keep work local. A user decides whether to commit, merge, package or release.
