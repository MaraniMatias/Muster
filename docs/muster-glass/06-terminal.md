# 06 · Pi and Neovim, terminal-first behavior

[Guide](README.md) · [Navigation](05-navigation.md) · [Pi mock](images/01-pi.jpg) · [Neovim mock](images/02-neovim.jpg) · [Focus mock](images/03-focus.jpg)

## Boundary of the redesign

The terminal center is a real terminal. Pi's prompt, tool output, token numbers, Neovim splits, file tabs, syntax colors and statusline in the images are simulated **child output**. Muster should not recreate or restyle any of them. No injected startup commands, plugins, RPC, extra title strip above the grid, parsing visible text or guessing the foreground program from a title. The user's dotfiles remain theirs.

## Pi state table

Keep the [Pi protocol and trust rules](../product.md), [parser](../../app/src/terminal/pi_status.rs) and existing foreground process checks. Render the verified task returned by the existing session path, not raw escape sequences. OSC 7501 carries explicit state, OSC 9;4 supplies at most progress. An explicit idle overrides progress. Keep handshake limits, the 4096-character bound, all-or-nothing validation and invalidation on process/command transitions. A prompt containing “Pi”, a reused title, time elapsed or silence prove nothing.

| Verified effective task | Proposed compact slot | Additional semantics |
| --- | --- | --- |
| Working | Working | Existing activity indicator only; full label “Pi, working”. |
| Blocked | Blocked | Amber, static, not an error. No tooltip claiming a permission or question that was not established. |
| Done | Done | Quiet. “Task complete” does not mean tests passed, files saved or review sent. |
| Error | Failed | Danger role, “Last task failed”. Do not invent retry commands. |
| None, idle, clear, unconfirmed, unrelated foreground | No state label | Do not carry an earlier task into a new command. Preserve normal program identification rules. |

**Intentional delta D03.** The current `pi_task_note` and `pi_row_state` deliberately leave Blocked neutral. [The test](../../app/src/sidebar_tests.rs) `a_pi_row_says_what_pi_is_doing` asserts an empty note. Prefer an explicit, compact presentation field from trusted task state rather than making the raw note string a state machine. Keep existing note wording for contexts that depend on it. If the product contract changes, document the visible slot, retain tests for failed/working/idle and add positive/negative coverage for Blocked without weakening parser or trust assertions. A status is informational, never a prompt to run an action.

Use the same presentation in the sidebar and proposed switcher. Keep an urgent glyph and full accessible status at minimum width. Tests should transition Working → Blocked → Working → Done → unrelated process; add invalid, unconfirmed and progress-only input. Never persist these statuses, display raw OSC messages, restart a session or alter worktree protection. Keep OpenCode indicators and session checks separate.

## Keyboard arbitration

Trace [window capture](../../app/src/app.rs) (`on_key` and `shortcut`), [macOS menus](../../app/src/menus.rs), [terminal input](../../app/src/terminal/input.rs), [terminal view](../../app/src/terminal/view.rs) and the child as **one pipeline**. An encoder test alone cannot catch a key consumed in a parent capture handler.

| Existing command | macOS | Linux mapping to verify |
| --- | --- | --- |
| Commands | ⌘⇧P | Ctrl+Shift+P |
| Open directory | ⌘⇧O | Ctrl+Shift+O |
| Open all changes | ⌘⇧G | Ctrl+Shift+G |
| New worktree | ⌘⇧T | Ctrl+Shift+T |
| Toggle panels | ⌘/ | Ctrl+/ |
| New terminal | ⌘N | Ctrl+N |
| Focus terminal | ⌘⇧Esc | Ctrl+Shift+Esc |

- Retain the alternate slash layout handling, including shifted 7 where recognized. Record actual key, modifiers, layout, focus, action count and child bytes. `shortcut` currently accepts N with or without Shift in its final match. Do not assume an unused chord based only on menu copy.
- On Linux, Ctrl+N is also Neovim insert completion. Ctrl+/ can be editor input. Measure before proposing a remap. D05 requires a separate decision across terminal, document, palette, menu, shortcuts help and key tests. Prefer a non-conflicting app action accessible via Commands over process-name heuristics. Keep current bindings until approved.
- With no overlay, test Escape, Ctrl+W followed by a direction, Ctrl+N/P in insert completion, Ctrl+R, Ctrl+C, Ctrl+D, Ctrl+[, Tab, Shift+Tab, Option/dead keys, composed characters and repeated keys. A child interaction should reach the child exactly once unless a documented app command owns it. Record baseline conflicts instead of hiding them.
- With a modal, preserve focus trapping and the current stack order. Escape first cancels the active drag/menu/composer as appropriate. Do not forward a modal keystroke to the PTY. Returning from a canceled picker restores the previous eligible target; a completed switch focuses the target child.
- AppKit can dispatch Copy/Paste through input actions before the key reaches the window. Keep both the menu and keyboard routes. Preserve selection-copy settings, refusal notifications, bracketed paste, existing multiline confirmation and terminal-specific paste checks. Never write clipboard data automatically when opening a session.

## Grid fidelity

1. Allocate the resolved body rectangle first. Tint the default canvas, not the cell glyphs or explicit program backgrounds. Measure cells using existing font metrics, keep ascent/descent rounding and the actual grid origin. Never apply an extra outer line-height factor. The bottom and right residual pixels must also be opaque.
2. Restore resize groups before computing final PTY bounds. Do not feed zero-size intermediate crops to the child. Verify a layout change preserves PTY identity, cursor, visible scrollback, selection and alternate screen according to existing resize/reflow behavior. Avoid redundant size notifications for unchanged cells.
3. Verify grid-to-pointer conversion with a known corner marker in both splits, over tabs, through layout changes and at two scale factors. Confirm cursor and IME candidate bounds agree with glyph locations. Preserve negotiated mouse reporting, links, terminal images and the current scrollbar modes.
4. Run Neovim with a clean test config and an independent representative config in the lab. Use a long file, splits, search, completion, visual selection, paste cancel/confirm and a dirty buffer. Toggle panels twice and switch to Pi and back. Neovim should retain its own buffer and mode; Muster must not pretend a Neovim buffer is its document draft.
5. Test a blocked Pi while another session receives output. No label should jump checkout or steal focus. Confirm the verified agent's live directory still protects the relevant worktree even when the row is grouped elsewhere. Never use a destructive real operation for this check.

See A04–A06 and A11 in [validation](11-validation.md). A simulated OSC fixture does not prove a real Pi release reports these states; record the Pi build and any unsupported cases separately.
