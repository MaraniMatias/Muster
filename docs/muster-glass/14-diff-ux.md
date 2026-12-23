# Diff comments · P07b, P07c and proposed P07d

## P07d · Inline note editor

**Proposal only · 2026-12-20.** No code changes. [Action plan](13-compact-migration.md#current-work-and-queued-requests). The user finds writing notes awkward even though the controls work. This review compared the 900 × 600 and 1440 × 884 captures with an independent design proposal. It was not a live desktop test.

**Keep:** click or drag in the + lane, immediate focus below the range, draggable endpoints, independent source selection and copy, keyboard access, and separate Save and Send actions. Preserve old/new coordinates, hunk and byte limits, stale-anchor protection and delivery rules.

**Why change it:** four arrows compete with the range label. The input starts at one line while two blue borders, instructions and actions take most of the space. Editing duplicates the saved text above the editor. Suggest changes is in the toolbar, away from the writing area. On wide screens the buttons sit far from the text.

### Resume in small steps

1. **Visual proposal only.** Compare [the current editor](evidence/p07c-diff-polish.jpg) with one alternative at both sizes. Show new, editing and collapsed states. Use the same code and range. Stop for feedback. No build, production edits or persistence work needed for this step.
2. **After approval, simplify the editor.** Try three visible lines growing to six, one focus border, full width in the narrow pane and a roughly 680 px maximum on wide screens. Keep a compact side/range label. Put precise endpoint controls behind it, retaining keyboard shortcuts and direct dragging. Group Suggestion, Cancel and Save with the input. Keep the shortcut beside Save. Do not overwrite typed text with a suggestion.
3. **Edit in place.** Replace the saved card visually while editing, not in storage. Cancel restores the original. Save updates the same note and excerpt. Keep the distinction between unsaved edits and the version included in a review.
4. **Decide draft behavior separately.** Today Escape cancels the gesture first, then discards the draft. Proposed: Escape during a drag still restores the previous range; otherwise collapse a nonempty draft to its first line. Reopen with click or keyboard, retaining text, caret and range. Agree on explicit discard, switching files, a second draft, stale patches and closing the window first. Cross-restart autosave is not approved. Do not change stored shapes in the visual pass.

Suggested layout, not final copy:

```text
New lines 47–48 ▾
┌──────────────────────────────────────────┐
│ What should change here?                 │
│                                          │
│                                          │
└──────────────────────────────────────────┘
Suggestion                Cancel   Save ⌘↵
```

**Implementation map:** [card and annotations](../../app/src/diff.rs), [draft and keys](../../app/src/review.rs), [gestures](../../app/src/diff/comment_lane.rs), [range validation](../../app/src/review/range.rs). Start from the existing worktree and preserve staged, unstaged and untracked work.

**Acceptance after implementation:** [mounted tests](../../app/src/inspector_tests.rs) for new/edit/cancel, Enter vs Cmd+Return, Escape, focus, copying, resize and stale changes. [Compare captures](../../app/src/workspace_visual_tests.rs) with both sidebars visible, including multiline text near the viewport bottom. Check the new minimum height against existing geometry tests and scroll-to-editor behavior. Verify with a real macOS mouse/trackpad before declaring native acceptance. Linux remains last.

## P07b and P07c · Direct selection for diff comments

**Implemented locally.** [P07c results and timings](13-compact-migration.md#p07c--diff-polish-and-performance) · [P07c comparison](evidence/p07c-diff-polish.jpg) · [Reference 05](images/05-review.jpg) · [Contract](../product.md#the-review-composer). Native macOS pointer acceptance remains open.

[![Single-line and range drafts, saved and excluded notes](evidence/p07b-comment-ranges.jpg)](evidence/p07b-comment-ranges.jpg)

## One gesture, one job

The place where the pointer goes down decides what the drag means. Only the narrow column containing the **+** starts or resizes a note. The code is a text surface, like the editor. Moving across the boundary while dragging must not change modes.

| Start here | Gesture | Expected result |
| --- | --- | --- |
| Comment column | Click + on line 48 | Open and focus one inline draft for line 48. No second click or start-line picker. |
| Comment column | Drag 48 → 52, or 52 → 48 | Preview the inclusive range in the toolbar without moving the source. Release to open one focused draft below line 52. Invalid targets show a warning. |
| Active comment range | Drag a handle or click + above or below the range | Adjust one end. Clicking below moves the end, above moves the start. Keep the input, caret, focus and suggestions. Escape during a resize restores the last range. A single-line handle extends either way. |
| Composer | Use the arrows before or after the range | Step the start or end one valid row. The + column holds the draggable handles; four buttons would not fit a single source row. |
| Code | Click and drag part of a line or several lines, then Copy | Copy exactly the selected source characters, preserving indentation and line breaks. No diff prefixes, line numbers or card text. No composer, review completion, terminal input or implicit paste. |
| Code with a note already open | Select text across a highlighted line | Text selection stays independent of the note mark. Copy uses the text selection. Keep the existing draft and range. |

**Example:** drag 52 → 48, type a comment, move the start to 47 and the end to 51. The visible range is now 47–51. Saving must persist that range and its exact source excerpt. Selecting `query.trim()` in the code afterward copies only `query.trim()` and leaves the note untouched.

## Implementation

- [Pointer handling](../../app/src/diff/comment_lane.rs) uses the public marker and decoration APIs. The lane costs one row-height of width and does not expand on hover. Wrapped source, pinned headers and annotations use painted positions. A drag can finish over source. Releasing off the patch cancels. Holding within 28 px of a valid edge advances one source row per 85 ms tick.
- [Range validation](../../app/src/review/range.rs) uses [patch coordinates](../../core/src/review.rs) from a single loaded file and hunk. The 8 KiB limit includes UTF-8 and newlines. A mixed-side drag is rejected. Moving the start explicitly from an addition to the removed block above it selects old code. Context uses its actual old or new number.
- [Draft ownership](../../app/src/review.rs) stays with the same text input. Neither the preview nor the saved mark takes the toolkit's selection. The editor, Copy note, Copy review and delivery retain their separate actions. A different comparison cannot inherit an unfinished range. No vendor or persistence changes.
- With the diff focused, select lines with Shift+Up/Down, then Option+Return (Alt+Enter). While writing, Ctrl+Alt+Up/Down moves the start. Add Shift to move the end. Plain Return inserts a newline. Cmd+Return saves on macOS. Escape cancels a held gesture before it cancels a draft.

## Verification

- **Before:** mounted tests and the 900 px capture confirmed the start-only picker, second +, partial code copy and the old selection-based mark. The new test for retaining a keyboard selection across + exposed the previous conflict.
- **Mounted interaction:** [tests](../../app/src/inspector_tests.rs) cover clicks, reverse drag, preview before release, both handles, one-line collapse and extension, focus, caret, stable card position, save/edit/cancel, folded files, refreshed patches, edge scroll, side changes and copying wrapped code with tabs and Unicode. Source tests also reject another file, hunk gaps and oversize excerpts.
- **Visual:** [synthetic captures](../../app/src/workspace_visual_tests.rs) at 900 × 600 and 1440 × 884, 2×. Compared Glass on blue, black and white, plus Graphite. The before/after pair uses the same one-line draft. The range and outdated examples show the changed controls, preserved footer and text labels.
- **P07b baseline:** headless Release on macOS arm64, Rust 1.100.1, `6512137` plus local P11 and P07b. Retained diff render averaged 2.28 ms for 100 rows, 2.49 ms for 1,000 and 3.35 ms for 5,000; 48 files with 3,840 rows averaged 3.32 ms. These fixture timings do not measure native frame latency.
- **Still manual:** use an isolated macOS Dev profile to check mouse and trackpad precision at both edges, fast wheel movement, switching apps mid-drag and focus after returning. Confirm live material contrast. Finish the UI/UX and macOS work before Linux.
