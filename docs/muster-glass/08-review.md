# 08 · Diff and review handoff to Pi

[Guide](README.md) · [Composer mock](images/05-review.jpg) · [Existing contract](../product.md)

## Review loop

1. Open Changes or use Open all changes. Confirm the checkout and effective origin in the title bar and the comparison description in the diff.
2. Pick the file and leave notes on the relevant old or new lines. A saved note is pending. A draft is not yet included. Editing a saved note does not apply the new text until Save.
3. Inspect which saved notes will be copied. Resolve outdated anchors or deliberately include them using existing controls.
4. Use **Copy review**, switch to the intended Pi terminal, check its branch and current prompt, then paste deliberately using the normal terminal path. Confirm any existing paste warning. Nothing in the review action should paste, send a newline, select Pi or start a command.
5. If the user only wants a snippet without completing the pending note, use **Copy note** on that individual card. Keep this action distinguishable from Copy review even when exactly one note is eligible.

## Comparison is window-wide

The mock's “Compare with main” in the body is shorthand. Keep the actual origin chooser in [titlebar](../../app/src/titlebar.rs); do not add an independent mutable origin in the inspector or header. Keep the existing choices, search, default-branch resolution per repository and fallback for a branch that another repository does not have. A branch, On disk and Staged do not describe the same change set. Preserve HEAD/index/working tree distinctions, detached HEAD labels and unknown-status behavior. Display the existing two-side label, for example `All changes · main ← feature`.

A change to origin asks for fresh totals, list and diff from the authoritative paths. Retain the current usable view until replacement is ready without implying the previous result belongs to a new base. Ignore out-of-date replies. Preserve stale-note detection and the effective origin in Markdown. Do not recompute totals from just the visible hunks.

## Diff layout and composer

[P07b](14-diff-ux.md) replaces the start-only picker. [P07c](13-compact-migration.md#p07c--diff-polish-and-performance) adds live feedback, identifies the current card and bounds marker work to the viewport. [Visual comparison](evidence/p07c-diff-polish.jpg).

- Keep [diff](../../app/src/diff.rs) lazy loading and windowed rows. Preserve sticky file headers, fold, open-file affordance only when that file still exists, a keyboard path to commands and current per-file position. Restore the anchor by file identity and source line plus intra-row offset. Do not reset to list index zero when a patch arrives.
- Honor the existing access to review from old and new lines, context menus, existing review affordances and the suggestion helper. Do not add a second diff engine or modify the pinned component. The line-number gutters must not unexpectedly change width on selection.
- Click or drag in the + column. Move the handles there or step either endpoint with the buttons flanking the range. Keep Save and Cancel reachable at 900 × 600. Check [keyboard controls and source limits](../product.md#the-review-composer).
- Keep a single loaded hunk and side per range. Moving the start onto a removed block above an addition explicitly switches to that block. Restore the last saved mark on Cancel. Copy uses only the reader's selection.
- A saved note card retains Edit, Copy and Delete with named buttons, tooltips and the current deletion confirmation. “Outdated” includes its existing recovery actions. Use muted context, readable comment text and a distinguishable draft border without requiring hue to understand state.

## Proposed Changes inspector projection

Read from the current [review state](../../app/src/review.rs), not a second copy of notes. Render changed files first, then a collapsible “Review notes” subsection. Use file + side and line range, one line of text, explicit outdated label and a stable note ID. Selecting an entry follows the existing review-item navigation and guarded transition, including checkout selection. Avoid swallowing close or switching session on hover.

When the inspector is short, keep Files/Changes and dock controls fixed; scroll the list rather than covering it with a fixed action block. An inspector action is a convenience mirror, not the only output path. In a terminal or document with no matching **open diff**, the mock's enabled Copy review is invalid: `start_review_export` requires the open diff checkout. Show **Open review** routed through guarded navigation, or omit the action. Never silently use the last diff or a different checkout. In the diff retain access to all output operations when the inspector is hidden.

Before invoking an output:

- Derive eligible counts from saved notes of the active diff checkout using the same `include_outdated` policy as the snapshot. Distinguish “3 saved · 2 included” from a total of three. If a draft is open, explain “Unsaved edits aren't included.” For an edit of an existing note the last saved version may still be eligible.
- Disable duplicate invocation while exporting, changing destination or loading OpenCode. Recheck on activation even if the button looked enabled. No eligible notes means no output. Keep the current error path for stale callbacks or missing checkout/repository.
- Recommended helper text: “Copying completes the included notes. Other notes and drafts stay here.” Do not reproduce the overly broad warning in the screenshots. A successful copy is clipboard success, **not** confirmation that Pi received the review.

| Existing operation | Effect on pending state |
| --- | --- |
| Copy note | One Markdown section, no review metadata, no completion. Outdated notes can be copied with the existing warning. |
| Copy review | On clipboard success close just the captured, still-matching note snapshots. No path or destination change. |
| Save as Markdown file | Existing new-file export and path rules. Finish only confirmed snapshots on success. No overwrite or directory-policy changes. |
| Send to OpenCode | Preserve destination/session choices, existing draft/queue checks, immutable round history and reconciliation. Complete only confirmed delivery. |
| Make Copy the default | Destination choice only; no clipboard, file or completion side effect. |
| Failed, queued or uncertain result | Pending notes remain. Keep the actual operation state and recovery action; do not show success or auto-retry a send. |

### Required race test

Start with A and B saved, C outdated and excluded. Begin copying A+B, edit B and save it, add D, then complete the copy. Only the captured A disappears. The edited B, excluded C and D remain. Repeat with A open in the composer: completion turns that edit into a new draft. A subsequent save cannot overwrite the completed note. Reopen the diff during round restore: an old callback cannot reinsert completed notes or clear the new loading state. Window-local suppression must not change unresolved round history in another window. See `complete_review_notes`, `review_note_key` and [inspector tests](../../app/src/inspector_tests.rs).
