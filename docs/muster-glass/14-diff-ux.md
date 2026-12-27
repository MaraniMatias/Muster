# Diff comments · P07b, P07c and P07d

## P07d · Inline note editor

**P07d.1–4 implemented locally.** [Action plan](13-compact-migration.md#current-work-and-queued-requests). Headless macOS captures cover in-place editing and collapsed drafts at both sizes. Native interaction remains unverified.

**Keep:** click or drag in the + lane, immediate focus below the range, draggable endpoints, independent source selection and copy, keyboard access, and separate Save note, Copy review and Save as Markdown actions. Preserve old/new coordinates, hunk and byte limits, stale-anchor protection and export rules.

**Before P07d:** four arrows compete with the range label. The input starts at one line while two blue borders, instructions and actions take most of the space. Editing duplicates the saved text above the editor. Suggest changes is in the toolbar, away from the writing area. On wide screens the buttons sit far from the text.

### Resume in small steps

1. **P07d.1 · Approved mockups.** [900 × 600](evidence/p07d-notes-900.png) · [1440 × 884](evidence/p07d-notes-1440.png).
2. **P07d.2 · Implemented.** Three lines growing to six, one focus border and a 680 px cap. The range opens First line and Last line controls. Direct dragging and keyboard shortcuts remain available. Suggestion fills only an empty editor. Cancel, the shortcut and Save sit beside it.
3. **P07d.3 · Implemented.** Only the edited note's saved card is hidden. Review output uses the saved version until Save. Cancel restores the original card. Tests compare the top edges of the editor and saved note, not their different vertical centers.
4. **P07d.4 · Implemented.** Escape cancels a drag or dismisses the range popover first. In the editor, it folds a changed draft and closes an empty new note or unchanged edit. The folded row shows a preview and the original side and range. Click Resume or press Option+Return in the diff to continue. Cancel explicitly discards changes. The single draft survives a diff switch in memory, not window closure. A stale draft retains its text and existing save restrictions. See the [interaction contract](../product.md#the-review-composer).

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

## P07i · Range controls

**Implemented locally.** In a 2–8 draft, clicking + at 7 used to leave 7–8. It now leaves 2–7. The comparison uses patch row positions, not old vs new line numbers. The midpoint adjusts the first line. Dragging a handle fixes the other end. Crossing it, crossing a hunk or dragging onto the opposite side leaves the committed excerpt alone. An explicit + click on a removal above an addition still selects the removed block.

The range popover shows both endpoint numbers. A captured drag dismisses the marker tooltip and suppresses new ones until release. The toolbar distinguishes an opposite-side target from an unloaded gap. The editor and code selection stay independent.

**Checks:** on macOS arm64, Rust 1.100.1, local changes over `84c6a50`, mounted tests cover the 2–8 case, crossing, keyboard and arrow controls, preview, saved excerpt and hash, tooltip bounds and hiding during drag. The gallery checks the open menu at 900 × 600 and 1440 × 884. Manual: repeat with mouse and trackpad near both edges, release over removed code, press Escape mid-drag and verify the saved lines. Native acceptance remains open.

## P07b and P07c · Direct selection for diff comments

**Implemented locally.** [P07c results and timings](13-compact-migration.md#p07c--diff-polish-and-performance) · [P07c comparison](evidence/p07c-diff-polish.jpg) · [Reference 05](images/05-review.jpg) · [Contract](../product.md#the-review-composer). Native macOS pointer acceptance remains open.

[![Single-line and range drafts, saved and excluded notes](evidence/p07b-comment-ranges.jpg)](evidence/p07b-comment-ranges.jpg)

## One gesture, one job

The place where the pointer goes down decides what the drag means. Only the narrow column containing the **+** starts or resizes a note. The code is a text surface, like the editor. Moving across the boundary while dragging must not change modes.

| Start here | Gesture | Expected result |
| --- | --- | --- |
| Comment column | Click + on line 48 | Open and focus one inline draft for line 48. No second click or start-line picker. |
| Comment column | Drag 48 → 52, or 52 → 48 | Preview the inclusive range in the toolbar without moving the source. Release to open one focused draft below line 52. Invalid targets show a warning. |
| Active comment range | Drag a handle or click + | Move the nearest end on click, first on a tie. A single-line handle extends either way. Keep input, caret and focus. Escape during resize restores the previous range. |
| Composer | Open the range label | The popover shows the first and last line numbers. Use its arrows to step one valid row without changing sides. |
| Code | Click and drag part of a line or several lines, then Copy | Copy exactly the selected source characters, preserving indentation and line breaks. No diff prefixes, line numbers or card text. No composer, review completion, terminal input or implicit paste. |
| Code with a note already open | Select text across a highlighted line | Text selection stays independent of the note mark. Copy uses the text selection. Keep the existing draft and range. |

**Example:** drag 52 → 48, type a comment, move the start to 47 and the end to 51. The visible range is now 47–51. Saving must persist that range and its exact source excerpt. Selecting `query.trim()` in the code afterward copies only `query.trim()` and leaves the note untouched.

## Implementation

- [Pointer handling](../../app/src/diff/comment_lane.rs) uses the public marker and decoration APIs. The lane costs one row-height of width and does not expand on hover. Wrapped source, pinned headers and annotations use painted positions. A drag can finish over source. Releasing off the patch cancels. Holding within 28 px of a valid edge advances one source row per 85 ms tick.
- [Range validation](../../app/src/review/range.rs) uses [patch coordinates](../../core/src/review.rs) from a single loaded file and hunk. The 8 KiB limit includes UTF-8 and newlines. A mixed-side drag is rejected. Moving the start explicitly from an addition to the removed block above it selects old code. Context uses its actual old or new number.
- [Draft ownership](../../app/src/review.rs) stays with the same text input. Neither the preview nor the saved mark takes the toolkit's selection. The editor, Copy note, Copy review and Markdown file export retain their separate actions. A different comparison cannot inherit an unfinished range. No vendor or persistence changes.
- With the diff focused, select lines with Shift+Up/Down, then Option+Return (Alt+Enter). While writing, Ctrl+Alt+Up/Down moves the start. Add Shift to move the end. Plain Return inserts a newline. Cmd+Return saves on macOS. Escape cancels a held gesture first. In the editor it folds changed work and closes an empty or unchanged draft.

## Verification

- **Before:** mounted tests and the 900 px capture confirmed the start-only picker, second +, partial code copy and the old selection-based mark. The new test for retaining a keyboard selection across + exposed the previous conflict.
- **Mounted interaction:** [tests](../../app/src/inspector_tests.rs) cover clicks, reverse drag, preview before release, both handles, one-line collapse and extension, focus, caret, stable card position, save/edit/cancel, folded files, refreshed patches, edge scroll, side changes and copying wrapped code with tabs and Unicode. Source tests also reject another file, hunk gaps and oversize excerpts.
- **Visual:** [synthetic captures](../../app/src/workspace_visual_tests.rs) at 900 × 600 and 1440 × 884, 2×. Compared Glass on blue, black and white, plus Graphite. The before/after pair uses the same one-line draft. The range and outdated examples show the changed controls, preserved footer and text labels.
- **P07b baseline:** headless Release on macOS arm64, Rust 1.100.1, `6512137` plus local P11 and P07b. Retained diff render averaged 2.28 ms for 100 rows, 2.49 ms for 1,000 and 3.35 ms for 5,000; 48 files with 3,840 rows averaged 3.32 ms. These fixture timings do not measure native frame latency.
- **Still manual:** use an isolated macOS Dev profile to check mouse and trackpad precision at both edges, fast wheel movement, switching apps mid-drag and focus after returning. Confirm live material contrast. Finish the UI/UX and macOS work before Linux.
