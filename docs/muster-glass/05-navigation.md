# 05 · Shell, navigation and session switching

[Guide](README.md) · [Pi and Neovim](06-terminal.md) · [Picker reference](images/04-switch.jpg)

## The top bar is a location, not another tab strip

Keep [TitleBar and crumbs](../../app/src/titlebar.rs) as the owner of system controls, drag regions, double-click behavior, traffic-light clearance and the single open crumb. Read the hierarchy left to right: workdir, checkout, current item or comparison context. Each crumb opens its existing searchable selection, not a new menu. A session crumb stays scoped to its checkout. The [comparison origin](08-review.md) stays in this bar.

**Target:** a visible `Commands` button with the platform shortcut, opening the existing palette. Use a button instead of an inert search field. Keep the panel toggle and Settings. Preserve the calculated crumb budgets, including full labels via tooltips and keyboard focus. Before allocating the Commands label, reserve native controls, the minimum crumb budgets, buttons and a draggable strip. At compact widths, collapse the legend and then the label to a named icon. Buttons do not drag the window. App shortcuts must not also reach a child when the action ran.

## Left column

1. Keep Home anchored first and out of reordering. Never restore the filesystem root as a workdir. Preserve the order stored by the workspace. Repository and plain-directory headings remain distinct from their child worktrees.
2. Give the heading name first claim on space; keep the path's measured common baseline when shown. At constrained widths elide path prefixes before truncating names. For identical directory names reserve the shortest distinguishing parent component that fits. Expose the full path to assistive technology and the existing tooltip. Never equate a display name to identity.
3. Branch rows retain disclosure, current Git information, context menu and protected close affordance. The mock's “5 files” is illustrative. Preserve the current additions/deletions slot where measured; use a file count only from a complete matching change set. Unknown totals are not zero. Do not query Git to decorate a row.
4. Under a checkout, show live sessions, the current preview/diff pin when applicable, and pending review items according to the existing [product distinctions](../product.md). Do not merge a pending note with a file pin. Preserve the single pin's kind, close behavior, return path and window-only lifetime. Opening a file or change clears the terminal's selected styling, not its process.
5. Keep New terminal, pending-start indication, rename/edit interactions, focused close button, worktree options and Open directory footer. A collapsed checkout hides its children, not their PTYs. Avoid relocating a row as Pi status changes. Make urgent state visible even in an inactive worktree; an optional aggregate on a folded row requires a trustworthy count, a label and room, otherwise omit it.
6. Drag starts on existing targets. Keep the dimmed source, one insertion marker, existing upper/lower heading hit regions, Escape cancellation and current allowed drops. Reordering preserves PTY identity. Follow-worktree changes grouping, not process cwd. Do not add an implicit shell command.

### Layout transition table

Use [TerminalWindow](../../app/src/app.rs) methods, not a second layout controller.

| Before | Event | Expected after |
| --- | --- | --- |
| Both panels, Side | Dock button | Below, Files/Changes below the tree, no duplicate divider. |
| Both panels, Below | Dock button | Side, inspector returns at its stored width. |
| Both visible | Close inspector | Sidebar only; Below gives its entire height back to the tree. |
| Both visible | Toggle panels | Body only. Title bar remains, including the way back. |
| Any panel missing | Toggle panels | **Both** visible with the retained layout. Invoking it from sidebar-only does not hide the sidebar first. |
| Any layout | Switch between Pi and nvim | Keep the chosen layout; no automatic redocking based on program name. |
| Late workspace load or native resize | Sizes arrive or layout finishes | Restore fresh measured groups where needed; record the clamped sizes actually drawn, not stale requested sizes. |

If hiding a focused inspector, restore terminal input only when the terminal owns the body. A document, diff or pending document target must not lose its focus to an invisible terminal. The footer in stacked mode belongs to the tree region. Keep content below the title bar, not a second full-window-height layout.

## Target: Switch session…

This is a **new search command**, not a replacement for Commands, Find files or the current scoped crumb. Start via `Commands → Switch session…`. Do not bind a new global chord until the [input audit](06-terminal.md) passes.

**Source.** Enumerate the window's live, selectable sessions using navigation membership and the terminal map as `session_rows` does. Collapsed is not closed. Do not list pending, archived, removing, stale or unavailable destinations. A row carries session ID, checkout ID, workdir ID, displayed session label, workdir/branch labels and optional trusted state. Use a short distinguishing path or stable ordinal for duplicate labels; never target by that ordinal. A typed branch matches its live children; this first version does not open a shell on a branch without sessions.

**Ranking.** Empty query lists previous distinct activations first, then remaining eligible rows in workspace order; mark the current one. Keep recency in memory for this window, append only after successful activation, deduplicate and prune closed IDs. If tracking all activation paths cannot be done without duplicating state, use workspace order and label the section “Sessions” until it can. For a query, normalize case and surrounding spaces, require each token to match label, workdir or branch, prefer exact name then prefix then substring, and use the stable ordering to break ties. Do not search PTY output, paths outside visible membership, notes or prompts. Changing status must not reorder highlighted rows.

**Interaction.** On open capture prior focus, close the originating picker through its existing identity check, focus the new input and give the first actionable result a visible highlight. Arrow keys move that highlight, Enter confirms, Escape closes only this surface, Tab remains within it. Pointer activation and keyboard confirmation use one path. With no matches show “No matching sessions.” With no eligible sessions, expose New terminal through its normal availability checks. Typing into the picker must not type into Pi.

**Confirmation.** Capture stable IDs from the actual presented result, verify the dialog still matches, then validate membership. Pass through `request_document_transition`. Revalidate after asynchronous Save or Discard and use the existing post-decision session selection logic in [sidebar](../../app/src/sidebar.rs); do not bypass guarded navigation by directly assigning `active_session`. If the target moved or exited, do not fall back to another row: refresh results or report “That session is no longer available.” Cancel, failed save or Escape preserves the previous selection. When successful, return keyboard focus to the actual target. Never activate a session simply because the query changed.

**Regression anchors:** `the_repository_heading_shares_one_baseline`, `the_sidebar_keeps_its_footer_inside_the_window`, `sidebar_drag_reorders_a_terminal_and_retains_its_pty`, `command_palette_filters_commands_and_restores_terminal_focus`. Add coverage for two same-named Neovim sessions, a collapsed blocked Pi, a target disappearing during Save and an old confirmation after rapid reopen.
