# 02 · Architecture and ownership

[Guide](README.md) · [Surfaces](03-materials.md) · [Decisions](12-decisions.md)

## Trace the current frame before editing it

```text
main.rs: init toolkit, theme, platform menus and window
  WindowOptions from app::window_bounds
    GPUI Kit Root / component WindowState (theme and overlays)
      TerminalWindow::render → workspace-root
        activation + title bar
        contested height: only the room BELOW the title bar
          Side:  [workspace tree] [body] [Files or Changes]
          Below: [tree / Files or Changes] [body]
          Hidden: [body]
          Body priority: diff → document → terminal → empty state
        tooltips / toasts / active dialog
```

Keep the current window, one toolkit root and a retained `TerminalWindow`. The diagram describes ownership, not a mandate to wrap every row in a view. Respect existing toolkit-provided layers as well as the app's dialog precedence. Preserve the first-click activation listener, title-bar drag regions, resize boundaries, Escape handling and `workspace-root` key capture.

### Change map

| Existing owner | Proposed responsibility | Must stay outside |
| --- | --- | --- |
| [main](../../app/src/main.rs), [window setup and layout](../../app/src/app.rs) | Resolve the effective shell before opening; feed consistent native options and drawing. Reuse frame state, panel groups, focus and body selection. | No per-frame settings reads, service calls or Git scans. |
| [theme](../../app/src/theme.rs) | Semantic shell tokens, metrics, contrast assertions and platform-independent role mapping. | No terminal ANSI mapping, platform probes or changes to grammar aliases. |
| [navigation](../../app/src/navigation.rs), [stored navigation](../../core/src/navigation/persistence.rs) | Existing identity, visibility, layout and dimensions. | No material state, recent-session index or TUI details in the workspace file. |
| [sidebar](../../app/src/sidebar.rs), [titlebar](../../app/src/titlebar.rs) | Draw the same session identity and state; retain independent placement budgets. | Never create a PTY, derive a status from output, or decide removal eligibility in a renderer. |
| [commands](../../app/src/command_palette.rs), [file search](../../app/src/command_palette/files.rs) | Reuse the existing command picker, focus restoration, active-source checks and confirmed navigation. | No duplicate catalog, global menu listener or permanent session-history store. |
| [terminal host](../../app/src/terminal/view.rs), [input](../../app/src/terminal/input.rs), [Pi status](../../app/src/terminal/pi_status.rs) | Continue to own grid, child input and trusted lifecycle. | Shell styling cannot edit PTY output or infer a Neovim mode. |
| [inspector](../../app/src/inspector.rs), [document](../../app/src/document.rs), [table](../../app/src/table.rs) | Alternate entry points and presentation over existing models. | No new writer, second source buffer or full-table render. |
| [diff](../../app/src/diff.rs), [review](../../app/src/review.rs), [rounds](../../core/src/opencode/rounds.rs) | Same draft and delivery policies rendered in more than one place. | Status badges cannot send reviews, clear snapshots or move an origin. |
| [worktree dialog](../../app/src/worktree_dialog.rs), [Git worktrees](../../core/src/navigation/worktrees.rs) | Present a validated destination preview. Keep request, reservation and Git authority unchanged. | Never use a display path as authority for a filesystem mutation. |
| [settings UI](../../app/src/settings.rs), [settings format](../../core/src/settings.rs) | One pending draft; eventual requested appearance only if approved. | Platform capability, resolved colors and fallback reasons are runtime data. |

### Minimal new seams, if earned

These are proposed responsibilities, not existing APIs. Start with private functions beside their consumers. No additional crate, toolkit fork, dependency or public symbol is required by the plan.

1. **Window material policy** (app): map requested mode, platform capability and accessibility constraints to effective mode plus a reason. Keep a testable pure decision separate from the platform reader. If multiple files need the policy, consider one private app module. The core owns only a persisted preference value if approved.
2. **Shell presentation** (theme): map the effective mode and current theme to a small set of chrome colors, strokes and radii. Use the current `Roles::of(cx)` for ordinary surfaces. Never mutate a global theme while rendering a window. If the toolkit can only express transparency globally, gate Glass rather than violating per-window isolation.
3. **Session presentation** (app): reuse `session_label` and derive concise status and accessible text from the same live terminal information as the sidebar. The switcher's snapshot holds stable identifiers and small strings, never an entity graph, terminal screen or filesystem handle.
4. **Review summary** (app): project pending note identifiers, line labels, paths, stale state and selected scope from the active review. Derive counts from this exact list or the eligible export subset, explicitly labeled. Do not persist a second list.

Only introduce a new entity for retained focus, input, subscriptions, cancellation or asynchronous work. Use semantic GPUI Kit controls for actions, tabs, menus, lists and dialogs. Do not replace their key handling with clickable text containers. Keep test identifiers stable and derived from the underlying item, not its row index.

## Event and lifetime contracts

| Trigger | Owner and transition | Failure handling |
| --- | --- | --- |
| Window opens | Resolve policy once, install consistent options, mount the ordinary root and paint the configured work background immediately. Restore measured panel sizes after navigation arrives. | Unknown material or missing proof resolves to opaque. No startup prompt loops. |
| Local toggle, docking or divider | Use existing panel commands; reset measured groups where the existing flow does. Read back clamped sizes after layout. | No layout mutation from a screenshot preset; transient visibility stays transient. |
| Open picker | Capture previous valid focus, a unique dialog identity and stable row IDs. Move focus to the input. | If an old confirm callback fires, compare dialog identity before closing anything. |
| Confirm navigation | Validate current target, enter `request_document_transition`, revalidate after any save prompt, then use the existing post-decision selection path. | Invalid target, cancel or save failure cannot select a neighboring row, clear the current document or change checkout. |
| Background completion | Capture only the request identity and needed owned values. Do I/O off the UI thread. Update on the GPUI context if the weak view, source and generation still match. | Drop obsolete callbacks without clearing newer busy state. Preserve the previous usable body and report recoverable errors. |
| Dismiss dialog | Close only the top surface. Restore prior valid input, unless confirmation selected a new target. | Fall back to the workspace when a focused control vanished. Do not focus the terminal through an editor or diff. |

### Lifetime boundaries and performance

- Per process: startup preferences and shared theme. Per window: navigation, body, effective presentation where supported, popup identities, transient MRU and active focus. Per session: PTY, title, Pi status and terminal state. Per request: query, origin, checkout and completion identity. Per draft: typed inputs, validation and submission state.
- Changing appearance must not invalidate a session ID. Changing an active checkout must invalidate any checkout-bound search. Closing a view must not keep it alive via a callback. Dismissing a dialog is not confirmation of a side effect.
- Never take a grid snapshot for a title label. Avoid rescanning all sessions on every grid paint. Invalidate display caches on membership, status, font, scale or active-target changes as appropriate. Reuse the current viewport-aware rendering and row measurements.
- Preserve the workspace's two-crate boundary: parsing, storage and Git policy remain toolkit-free in core; window state, GPUI entities and terminal rendering remain in the app. No writes to `vendor/`, audit pins or lockfiles for a styling experiment.
