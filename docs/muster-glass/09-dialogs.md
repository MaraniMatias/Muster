# 09 · Worktree dialogs, preferences and overlays

[Guide](README.md) · [Create mock](images/06-worktree.jpg) · [Preferences mock](images/09-settings.jpg)

## Shared overlay contract

Use existing GPUI Kit dialog, sheet, menu and focus mechanisms. Polish their content and semantic roles; do not add a second scrim, synthetic overlay window or nested modal to get a blurred screenshot. The illustration's defocused background communicates modality. A solid dimmer is acceptable and preferred if blur is expensive. Fields and error text remain opaque. Anchor the footer inside the viewport; scroll the body first. At minimum size, verify the first and last controls, error recovery and the complete close path.

One overlay owns input. Preserve active-dialog, sheet, confirmation, palette, worktree request and editor guards. Escape dismisses only the top dismissible layer. A blocked operation must not be canceled by clicking behind it. Focus returns to the valid invoking control or to the newly confirmed destination. Maintain meaningful heading, button and error labels for assistive technology. Toast text does not replace an actionable validation error in the dialog.

## Create worktree

[Dialog](../../app/src/worktree_dialog.rs) · [Request owner](../../app/src/app.rs) · [Git authority](../../core/src/navigation/worktrees.rs)

| State | Visible behavior | Invariant |
| --- | --- | --- |
| Opening | Repository identity, Task name, New branch, Starting from branch. Indicate defaults loading. | The active draft and repo ID own the request. Do not submit while defaults load. |
| Ready | Show estimated path below inputs if it can be computed from the existing validated rule. Keep editable branch and base. | Do not overwrite manually edited fields with delayed defaults. Invalid input is not a destination. |
| Submitting | “Creating…”; retain current busy and cancel rules. | Exactly one background call. Enter and click cannot race into a second call. |
| Refused | Keep values, display the actual error and route focus back to the field when known. | Do not create a shell or silently retry with another branch. |
| Success | Close draft, merge the resulting checkout, persist through existing paths, refresh totals, request its shell. | Preserve membership revision and selection. If shell startup fails, distinguish a created worktree from a failed terminal. Do not run creation again. |

**Path preview:** core resolves the primary root, uses `.worktrees` and `sanitize_component(task_name)`. It is the task component, not the branch label, that names this directory. Reuse the same pure logic if a shared preview seam is appropriate; do not duplicate sanitization in the view. If root resolution requires I/O, use an existing validated result or a bounded background request keyed by draft and repository. Prefer a relative preview or no preview to a guessed absolute path. Changing the task does not create a folder. The string displayed in the dialog is never an argument to a shell.

On submission keep nonempty UI validation, literal Git branch validation, base resolution, branch occupancy, existing-destination and parent checks, and actual core error handling. Revalidate at operation time even after a valid preview. Test stale defaults from a prior opening, duplicate branches, invalid literal names, unavailable bases, a repo disappearing mid-dialog and a destination created after preview. No remote fetch is implied.

## Archive and remove are different actions

Restyle, do not redesign, destructive semantics. Keep archive distinct from deleting files and deleting a branch. Preserve dirtiness and detached/unreferenced commit warnings, required acknowledgments, default branch retention, busy states, current checkout identity checks, pending operations, active PTYs, Pi and OpenCode checks, unreadable activity handling and removal reservations. Never infer safety from hidden, folded or quiet rows. Do not route the ordinary row close directly to deletion. Use the existing fixture tests, not a live personal repository. No destructive action is authorized by this guide.

## Preferences: target and persistence gate

Preserve the current four sections (Interface, Terminal, Editor, Review notes), shortcuts access, existing options and Apply/Cancel model. Keep the keyboard picker and three clickable previews synchronized. Automatic follows the platform, Glass illustrates the requested effect, Graphite stays opaque. Help describes the **effective** result. Never use the desktop or a real document as preview content. Keep draft booleans as checkboxes, not the live switch drawn for sticky rows in the mock. No live alpha slider, free-form color entry, sync service or separate visual-settings file.

| Requested choice | Description shown | On unsupported system |
| --- | --- | --- |
| Automatic | Use the recommended panel style for this system. | Graphite |
| Glass | Blur the background behind navigation panels. | Explain why unavailable; preserve an already saved request. |
| Graphite | Use opaque panels. | Graphite |

The requested configurable blur uses [Core settings](../../core/src/settings.rs) → `appearance`. Persist `mode` (automatic, glass or graphite) and the three independent whole percentages `terminalOpacity`, `editorOpacity`, `diffOpacity`. Default to 90 and clamp to 85–100. Graphite keeps the values but disables their controls. Never persist platform capabilities or a temporary accessibility override.

The manually editable preferences differ from the strict native workspace and review rounds. **Never** add these keys to the latter or change their unknown-field rules. Do not move review storage from navigation. Geometry remains in its window file. No persistent MRU, panel visibility, terminal tabs or per-worktree theme.

### Apply lifecycle

1. Open a fresh [settings draft](../../app/src/settings.rs). Retain all existing inputs even when changing sections. Selecting a mode changes only the draft. A broken file shows its error and prevents Apply; it must never be replaced with defaults.
2. Preserve the four numeric fields' existing clamp and write-back behavior. Validate the new choice as one of the approved spellings. Serialize the same complete snapshot on the existing background path; retain `SETTINGS_SAVE_LOCK` and draft identity checks.
3. Cancel, Escape or dismiss before save means no write or runtime mutation. During save reject duplicate Apply and honor the existing dismissal rules. Failure keeps editable values. Late success cannot close a replacement draft.
4. Update appearance in place on successful Apply. Never close a live session. Accessibility overrides apply immediately, even while a draft is open.
5. Verify settings missing the field, supported choices, unknown choice, malformed JSON, concurrent windows, denied save and relaunch under different system settings. No location other than the approved preferences path may be written for appearance.

### Other overlays

Preserve existing keyboard-shortcuts sheet, command picker, dirty-document prompt, terminal close confirmation, paste confirmation, note deletion, export cleanup, OpenCode choice and failure dialogs. Test at least one positive and one cancellation path per family. Use the app's current tooltip delay, keyboard labels and toast layers; avoid rendering a tooltip above a blocking dialog.
