# 10 · Screen atlas

[Guide](README.md) · [Validation](11-validation.md)

The eleven JPEGs are resized copies of the second design pass, stored here so a future checkout does not need the original Downloads folder. They show simulated sessions, code, data, wallpaper, run results and window chrome. They are not captures of a running build and must not become pixel-perfect test baselines. Open any image for detail.

| # | Reference | Compare against | Important correction |
| --- | --- | --- | --- |
| 01 | [macOS · Pi](images/01-pi.jpg) | [State and input](06-terminal.md) | The PTY draws Pi. With no matching open diff, navigate to review instead of enabling Copy review. |
| 02 | [macOS · Neovim with stacked Files](images/02-neovim.jpg) | [Panel behavior](05-navigation.md) | The editor owns the splits. The user chooses the dock. Preserve the tree footer in its own region. |
| 03 | [macOS · Focus](images/03-focus.jpg) | [Grid](06-terminal.md) | Existing hidden-panels state. Do not add a second persisted layout or create an inset at the cost of cells. |
| 04 | [macOS · Session picker](images/04-switch.jpg) | [Switcher](05-navigation.md) | Proposed command, not system window switching. Session rows point to live IDs; the list is not conversation history. |
| 05 | [macOS · Inline review](images/05-review.jpg) | [Review](08-review.md) | Keep the title-bar origin and actual header. Copy review completes matching included snapshots only. Keep individual Copy note. |
| 06 | [macOS · New worktree](images/06-worktree.jpg) | [Dialog](09-dialogs.md) | The proposed directory preview is advisory. The actual validated task and repository determine location. |
| 07 | [macOS · Markdown](images/07-markdown.jpg) | [Documents](07-files.md) | Keep Copy path, grammar and save actions even if not drawn. Sample commands and shortcuts in the document are not executable instructions. |
| 08 | [macOS · CSV](images/08-table.jpg) | [Tables](07-files.md) | No reformatting source numbers or inferring full dataset size from samples. Preserve limits. |
| 09 | [macOS · Preferences](images/09-settings.jpg) | [Draft policy](09-dialogs.md) | Preview tiles are proposed. System accessibility takes priority. Keep the entire existing form. |
| 10 | [Linux · Pi](images/10-linux-pi.jpg) | [Graphite](03-materials.md) | The top system frame is illustrative and compositor-owned. Match features, not desktop chrome. |
| 11 | [Linux · Neovim](images/11-linux-neovim.jpg) | [Keyboard matrix](06-terminal.md) | Validate child key ownership and mouse coordinates under both Linux backends. |

## Compare identical tasks

**Pi on macOS → Linux.** Verify status words, checkout identity, selected session and Changes remain equally easy to locate. The same content should be readable if transparency is unavailable.

[![Pi, macOS](images/01-pi.jpg)](images/01-pi.jpg)
[![Pi, Linux](images/10-linux-pi.jpg)](images/10-linux-pi.jpg)

**Neovim: stacked → focus → Linux.** Treat the child as a single terminal surface even when it paints multiple windows. Compare shell allocation and input focus, not the user's colorscheme.

[![Neovim with stacked panels](images/02-neovim.jpg)](images/02-neovim.jpg)
[![Neovim with hidden panels](images/03-focus.jpg)](images/03-focus.jpg)
[![Neovim on Linux](images/11-linux-neovim.jpg)](images/11-linux-neovim.jpg)

**Context and handoff.** The picker should identify a branch before activating it. The review should distinguish the saved note from the one still in progress.

[![Recent sessions](images/04-switch.jpg)](images/04-switch.jpg)
[![Inline note draft](images/05-review.jpg)](images/05-review.jpg)

**Creation, documents and preferences.** Check input values, table geometry, selection and action availability at compact widths, not only at the illustrated size.

[![New worktree](images/06-worktree.jpg)](images/06-worktree.jpg)
[![Markdown](images/07-markdown.jpg)](images/07-markdown.jpg)
[![Data table](images/08-table.jpg)](images/08-table.jpg)
[![Settings](images/09-settings.jpg)](images/09-settings.jpg)

## Missing states to capture during implementation

Collect real, sanitized captures of loading, no checkout, empty Changes, refused reads, an external edit conflict, a hidden inspector with a draft, outdated anchors, restore/queue uncertainty, busy creation, invalid settings, keyboard focus, narrow layouts, high contrast, Reduce Transparency and an unsupported compositor. Label them with case ID, platform, revision, scale and mode. Do not overwrite these design references or record real terminal history.
