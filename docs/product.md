# Muster — product contract

What Muster does and why: the behaviour a change has to preserve. Read this
before changing anything a person sees. Coding rules live in `docs/rules.md`;
the reasons behind these shapes live in `docs/decisions.md`.

## Index

- Layout and the native UI design system
- The macOS bundle
- The Files panel
- The window's own size
- The sidebar rows
- The workdir order
- Worktree removal
- The pane and its view row
- The delimited table
- The file tree
- The document pane
- The diff origins
- The diff's header and the reader's place
- The review composer
- Terminal images
- Terminal links
- The Pi integration

- Creating a worktree
- The preferences panel
- The tooltip

## Native UI design system

The reasoning behind this system — why the terminal palette is separate, why
the text face sets the row height, why syntax has two tables, why file icons
have their own palette and generator, and why motion is off — lives in
`docs/decisions.md`.

`app/src/theme.rs` owns the app's dark palette, semantic roles, and common
control styling. UI chrome uses the platform UI font; Fira Code is reserved for
the terminal, source editor, diff text, and other code/text previews. Do not use
Legacy as the authority for native UI appearance. Keep product colors and state
colors in the theme instead of adding raw color values at call sites.

On macOS the title bar and both side panels share one native blurred
background. Reduce Transparency or Increase Contrast switches the window to
opaque Graphite in place. Other platforms use Graphite. Neither choice changes
row heights, panel geometry or the terminal grid. Glass also exposes the
blurred backdrop behind the terminal canvas, source editor and code diff.
It never attenuates text, explicit terminal colors, selections or controls.
In Glass, dialogs, alerts, context menus, select lists, popovers and
notifications use a darker translucent tint over the workspace. Only
their backing is translucent. Graphite and accessibility overrides restore
opaque surfaces. Empty states, rendered documents and tables stay solid.
Like the terminal, the source editor and patch viewer fill their panes without
outer padding. Their toolbars use the same surface and opacity as the code,
with 2 px of edge padding. Keep the native gutters and button hit areas.

The 32 px title bar keeps Toggle panels immediately after the platform's
leading inset. The DEV badge stays beside that control. A folder, branch
and active item form the path; the final label is the current file,
terminal or comparison origin. Crumbs keep their full accessible names
and tooltips. Closing a menu stops preparing its rows. On wide Macs the
path starts near the work area, capped to leave room for long names.
Focus mode brings it back beside Toggle panels. Commands and Settings
stay on the right with at least 48 px of free drag space before them.
Below 1140 px Commands keeps its icon, tooltip and shortcut. In focus
mode on macOS at 1140 px and above, the same panel control reads
**Show panels** and shows ⌘/. Smaller windows keep its icon, accessible
name and tooltip. Restoring panels preserves the split. If a focused
inspector disappears over a diff or document, the workspace keeps the
restore shortcut available without sending keys to a hidden terminal.

Use the toolkit's semantic button variants consistently: default for ordinary
actions, primary only for the commit action in a decision area, danger for
irreversible/destructive actions, and ghost/text for quiet toolbar or inline
actions. Disabled controls stay visibly disabled without changing a primary or
destructive action into a misleading neutral action. Native controls and
in-app commands use the default arrow cursor; reserve the pointing hand for
actual external links.

Use one compact geometry system across screens: 4px corners on controls and on
the small overlays the toolkit draws (a menu, a popover, a picker's panel),
8px on the large surfaces over the window (a dialog, a notification, a command
palette), a small set of sizes for compact rows/toolbars and regular actions,
and consistent input/select heights within a form. The two radii live in the
theme — `Theme::radius` and `Theme::radius_lg` — so a button, a field and a
picker wear the same corner without a call site naming it. Draft preferences
use checkboxes rather than switches. Confirmations use GPUI Kit dialogs; native
file and directory pickers remain native, and a path typed by hand is the
second answer when the native one cannot open. Prefer semantic toolkit sizes and
shared helpers over one-off dimensions: a control's height is its size tier,
and a number in a call site is a row's own geometry rather than a control's.
Keep hover, pressed, selected and focus-visible distinct; a selected row must
remain selected while hovered. Selected navigation uses its own surface and
text state, not a one-sided accent bar.

Keyboard focus uses the toolkit's thin-focus mode rather than its 3px outer
ring: fields tint their border and padded buttons draw a 1px edge or inset
line. Unpadded text buttons draw that line outside their bounds, so leave room
for it rather than clipping it. Never suppress a control's keyboard focus.

`Roles::row_rest` and `Roles::row_hover` are the one place a row's state-to-
colour combination is decided. GPUI refines hover after the rest style, so a
selected row's hover must preserve its selected treatment.

## On macOS, the app is the bundle

An executable has no icon of its own on macOS: the icon, the name Finder and
the menu bar show, the version in Get Info and the category are what
`Info.plist` says about the `.app` around it. `scripts/bundle-macos.sh` is that
`.app`. It keeps Legacy's identifier, name and copyright. The bundle uses
`app/assets/icon.icns` for the Summit icon, a dark M on an amber gradient.
The About panel and Linux package use the same artwork at 512×512 in
`app/assets/icon.png`.

The menu bar is `app/src/menus.rs`, and it is macOS-only by call site: the
same two submenus the Tauri build had. The Edit
submenu is not decoration, and it is the one part of the menu that changes
behaviour rather than adding it — AppKit answers a key equivalent before the key
reaches the window, so `⌘C`/`⌘V` arrive as `input::Copy`/`input::Paste`, which is
why `TerminalView` listens for those two as well as answering the keys itself.

`LSMinimumSystemVersion 15.0` in that bundle is a claim; `.cargo/config.toml` is
what makes the build enforce it. The two are one decision: if the floor moves,
both move, and if a build fails with an unavailable API then that API is the real
floor rather than the number that was written down.

The title bar's Commands button opens the same palette as Cmd+Shift+P
(Ctrl+Shift+P on Linux). At compact widths the search icon keeps its tooltip
and accessible name. In the Files tab, the search button opens Find files
directly when the current checkout is eligible. At side widths of 260 px or
more the action shows its label; in narrower and stacked layouts it uses a
named magnifier to keep room for files. Both buttons respect the
same modal and editing exclusions as command shortcuts. A folded review
draft or one retained outside the current diff does not block commands.
Focus terminal is available only when the shell is visible. Closing the
palette with Escape returns focus to the previous editor or diff.

Find files uses 26 px rows with the file icon, basename, parent directory
and an available Git marker. Search and confirmation use the full path,
not the shortened label. The first 100 matches are shown, but refining
the query searches the whole catalog again. A result that waits for a
save or format must still belong to the active checkout when it opens.
The highlighted result follows the keyboard even
when a background notification redraws the dialog. A file becomes the
tree selection only when the latest read succeeds in the active checkout.
Cancel, an obsolete read and a failed open leave the previous selection
alone; a successful retry updates it. If a picker is canceled as it opens,
its deferred focus request must not take focus from the restored view
or a newer picker.

The **+** in the fixed Workspaces header opens the directory chooser.
Its tooltip shows the keyboard shortcut. There is no duplicate footer button.

Commands → Switch session… includes folded worktrees. Each search word
must match the session, repository or branch, ignoring case. Full session
names rank first, then whole tokens, prefixes and other matches, retaining
workspace order within each group. A 26 px row separates the program
icon, session, repository, checkout and Pi status. Pi badges follow the
sidebar while the picker is open. A status update does not reorder results,
change the query or move the keyboard highlight. The current
session is distinct from the highlighted destination. An empty result
offers Escape, not an invalid switch. The leading number distinguishes
duplicates and stays fixed during filtering. Confirmation uses stable IDs,
not the number. Missing,
archived or removing checkouts and exited sessions are excluded. The target
is checked again after an in-flight save or format. If it has closed,
the editor and its edits stay in place. A successful session switch keeps
the editor's unsaved changes in memory.

When a shell exits, Muster removes its session. Only a terminal that
still owns keyboard focus when cleanup finishes passes focus to the
remaining terminal. Closing a background session leaves typing in the
editor or command palette. A new terminal starts a new shell; it does
not reconnect to an exited process.

## Where the Files panel sits

With no usable checkout there is no inspector slot, regardless of the saved
dock position. The center offers Open directory, or New terminal when a
checkout has no session, with the corresponding shortcut. Opening a workspace
disables the action without changing the saved panel preference.

Commands, Find files and Sessions share a compact list and a footer with the
available keys. Empty lists do not suggest Enter. Commands display their
existing bindings and keep the selection synchronized with the filtered list.
The Commands list fits ten compact rows plus its scaled padding above the footer.

The window has two shapes, and the Files and Changes panel is in one of them.
Beside the body, it is a column of its own at the right of the window; under
the sidebar, it is the lower half of the sidebar's own column, and the workdirs
and their terminals are the upper half.

**The button is in the panel's own header.** It sits at the right of the strip
that carries the Files and Changes tabs, and the glyph it wears is the place the
panel would go: `PanelBottom` while the panel is beside the body, `PanelRight`
while it is under the sidebar. It is not a preference and it is not in the
settings panel: it is the way between two shapes of the same window.

**The panel can be hidden on its own.** The adjacent Close icon points to its
current position. The sidebar stays visible and takes the full column height
when the panel was below it. The title-bar toggle and its shortcut restore
both panels when either is hidden. Hiding the panel does not change its saved
width, split or position, and visibility is not written to disk.

**The panel's own edge follows the shape.** The border that separates it from
the body is drawn only while it is beside the body; under the sidebar the
divider between them is the group's own handle, and a border there would draw a
second line beside it.

**The column divides in a share, and the divider is draggable.** The sidebar
keeps the larger part of the column and the Files panel the smaller one, and
the split is a share of the column's height rather than a fixed height each, so
the column divides the way it was drawn whatever the window's height is.

**The file keeps the shape the window was left in.**
`~/.muster/native-workspace.json` holds it as `panelLayout`, and it is one of
the reasons that file's shape changed: a file written before the field existed
is not this build's file, and it is refused by name rather than read through.
See **Stored shapes** in `docs/rules.md`.

**The file keeps the size the panels were left at.** The sidebar's width is
`sidebarWidth`, the Files panel's own width is `panelWidth`, and the column's
split is `columnSidebarShare`: a share of the column's height, because a
height would not divide the way it was drawn in a window of another size. The
panels are drawn at the sizes the file holds, which is not the same as
*offering* them those sizes: a resizable group remembers the size it measured,
so a size that arrives after the group was drawn — the file is read while the
window is opening — is ignored by the group. The window therefore hands the
panels a fresh group when the file's sizes arrive, and the group takes the
size the navigation holds.

**The file keeps the widths the window drew at.** A group rescales its slots
when the window is resized, so the width a panel is drawn at after a resize is
not the width the file kept: the group's own resize callback answers a drag,
and nothing answers a window. The widths are read back after the frame that
noticed the resize, because the group lays its slots out after the frame is
built, and the file is written then.

**A width the panel may not take is not a width it was drawn at.** A group
rescales its slots without regard for the limits the panels declare, so the
size it holds can be one the panel may not take — and the panel is then drawn
at the limit. The file keeps the limit, because that is the width on screen:
keeping the size the group held instead loses the width the window is drawn
at, and the next window comes back at a width the window was never drawn at.

The rules it depends on, each pinned by a test:

- **The button moves the panel, and the file keeps the move.**
  `the_files_panel_can_be_moved_under_the_sidebar` in `app/src/app_tests.rs`.
- **The file keeps the shape.**
  `the_workspace_file_keeps_where_the_files_panel_sits` in
  `core/src/navigation/tests.rs`.
- **The panels are drawn at the sizes the file keeps.**
  `the_panels_are_drawn_at_the_sizes_the_file_keeps` and
  `the_column_keeps_the_share_the_file_keeps` in `app/src/app_tests.rs`, and
  `the_workspace_file_keeps_the_size_of_the_files_panel` in
  `core/src/navigation/tests.rs`.
- **A size that arrives late is taken.**
  `a_size_that_arrives_late_is_taken` in `app/src/app_tests.rs`.
- **A dragged divider and a resized window are both kept.**
  `a_dragged_divider_is_kept`, `a_dragged_panel_divider_is_kept`,
  `a_dragged_column_divider_is_kept` and
  `a_resized_window_keeps_the_panels_widths` in `app/src/app_tests.rs`.
- **A resized window keeps the widths at their limits too.**
  `a_resized_window_keeps_the_panels_widths_at_their_limits` in
  `app/src/app_tests.rs`.

## Running Muster Dev

Launch the executable directly with `--dev` and an optional project
directory. The window says **DEV**. The process selects `~/.muster-dev`
before opening the lock or reading settings; without the flag it uses
`~/.muster`. One instance of each profile may run simultaneously.
Use `--` to end option parsing for a literal directory named `--dev`.

Workspace, terminal restoration, geometry, preferences, logs and cached exports belong to that profile. Checkout exports use
`.muster-dev/reviews/` in Dev. Removal checks include ignored review
files from both profiles. Existing data is neither copied nor migrated.
The project, Git metadata, shell home and external agent services are
**not** isolated. Do not remove a worktree open in the other instance.

## The window's own size

The window keeps its own size, and its own file keeps it: the size a window
was left at is the size the next launch opens at.

**It is the window's file and not the workspace's.** The window's frame is the
window's, and the workdirs on the panel are the workspace's, so the size lives
in `~/.muster/native-window.json` beside the workspace file. The workspace
file's shape therefore does not change because a window was resized, and the
workdirs a person has are not lost when it does.

**The size kept is the windowed one.** A maximized window's own bounds are the
screen's, so the size it had before it was maximized is what is kept: a window
that is left maximized comes back maximized, and comes back to that size when it
is un-maximized. The other platforms say the restore size themselves; macOS
does not -- a zoomed window there reports the screen's bounds and not the size
it was zoomed from -- so the size it had before is the one that is kept.

**A window that opens maximized is opened at that size and then zoomed.** The
toolkit asks the platform to zoom the window it has just opened, so the size to
come back to is the size the file keeps.

**It is written when the window is left.** The size is read while the window is
there, and written to the file when the window is closed or the application
quits.

The rules it depends on, each pinned by a test:

- **The file keeps the window's size.**
  `the_window_state_round_trips` in `core/src/window.rs`.
- **The window opens at the size the file keeps.**
  `the_window_opens_at_the_size_it_was_left_at` in `app/src/app_tests.rs`.
- **The window's size is kept while it is there, and reaches its file.**
  `the_window_keeps_the_size_it_was_left_at` and
  `the_window_keeps_its_size_in_its_own_file` in `app/src/app_tests.rs`.

## Compact sidebar

The **Workspaces / Open** selector and **+** button stay fixed while the tree
scrolls. Workspaces is the default. Open keeps only directories and worktrees
with terminals (including launches), files, previews, drafts or diffs. Its
count includes folded items, counts an edited preview once and excludes
saved note links and Git status. Each view retains its own folds and scroll
position while the window is open. Switching does not change the active pane.

Settings → Appearance → Open items layout defaults to Tree. Compact combines
the repository and worktree on one line, with repository actions on right-click.
Both layouts retain New terminal below each available expanded group.
The selected view and layout are saved in settings.
An 8 px gap separates workdirs, expanded or folded, without a divider.
Repository headings stay 30 px tall even when the tree scrolls, worktree and session rows 26 px.
Long branch names keep their prefix and truncate only at the end. Hover
to see the full name. A repository keeps its disclosure, folder and
actions visible even when folded. The path yields to the repository name first. Indentation
separates repositories, worktrees and sessions. The active worktree name
stays bold when its terminal or document owns the selection. A directory
outside Git has one heading with its name and path, and its sessions
appear directly below it. The **New terminal** row below each expanded,
available directory or worktree spans the panel and aligns with its sessions.

Each session keeps its activation and close controls, keyboard order and
drag targets even outside the scrolled viewport. Only the noninteractive
glyph, name and status use the current frame's visible bounds to skip
work. A rename input stays mounted, and activating the accessibility tree
restores presentation for all rows. Pointer presses must not steal focus
before a close prompt: Escape returns to the previous terminal.

The active, expanded worktree can show the last known file count beside
the Git signs when status and line totals are available. A status error
suppresses the count. Hover or keyboard focus replaces the summary with
line totals. The close action keeps its own slot.

In Workspaces and both Open layouts, clicking a Git worktree's chevron,
icon or branch folds or expands it without navigating. In compact Open the
repository name is part of the same target, and dragging the row reorders
the repository without folding it. Pressing the Git summary on the right
selects the worktree without dragging or toggling the tree. The file count
stays clickable when hover replaces it with shorter totals. When there are
no line totals, an icon marks the same target. A known clean worktree shows
a terminal icon and opens its terminal. Otherwise the Git icon opens changes
or waits for Git to determine whether there are any.

## The unfinished work in the sidebar

The first edit fixes the document in its current slot. A visible dot marks
unsaved changes and the accessible name includes “edited”. Switching
to another file, diff, terminal or worktree keeps the editor and original
disk baseline in memory. Saving or undoing back to the baseline removes
the dot without turning the document back into a preview.

Review notes form a separate group at the end.
`ReviewState::noted_paths` groups included notes by file. The same
include-outdated setting applies to counts and review output. A note row
is a jump to a saved annotation, not a duplicate of the diff's return
action. The inspector can also select a specific outdated note without
including it in review output.

A row has one accessible label, such as `code.rs (edited)` or
`notes.txt (2 notes)`. The visible marker has its own space, so a long
filename can shorten without hiding the state. Edited documents have
a separate close control. A note is deleted where it was written.

Three rules the rows depend on, each pinned by a test in
`app/src/sidebar_tests.rs`:

- **One open thing, one selected row.** The item row wears the selection, and
  the terminal row and the workdir row give it up: the workdir row stands in for
  "this is what the pane is showing" only when nothing inside it is.
- **Navigation preserves edits.** The Files tree, Changes list and workdir
  rows use the same navigation path. An edited file opens its own retained
  editor, including from a different worktree.
- **A row is drawn only under a workdir the panel still shows.** Notes outlive
  the worktree row they belong to, so an archived or removed workdir takes its
  rows with it by simply not being drawn, and restoring it brings back the ones
  its review still holds.

A row's label is **one line**. The room a name has is not the same all the
time: hovering a worktree reveals the figures and close button. Available Git rows
reserve the close button's space even at rest so the Git target stays aligned.
A name that no longer fits is cut with
an ellipsis, never wrapped onto a second line, which would spill out of the
row and over the one below it. The same holds for the heading's name and path,
for the terminal rows, and for the row that says a terminal is starting: that
one is also held inside the panel rather than running under its edge.

The heading's name and path are **one line of text**, and one line of text has
one baseline. The name is 14px and the path 11px, and a smaller text's
baseline sits nearer the foot of its own box, so aligning the two boxes at the
foot leaves the path hanging below the name. The path is lifted by the
difference — computed from the font's own metrics, because the UI font differs
per platform — so the two share the name's baseline and the path's caps start
where the name's lowercase starts. `the_repository_heading_shares_one_baseline`
in `app/src/sidebar_tests.rs` pins it.

The Workspaces header stays fixed above the scrolling tree. It shares its
tab row and bottom border with Files / Changes. See `only_the_workspaces_header_opens_directories_in_the_sidebar`
in `app/src/sidebar_tests.rs`.

## The order of the workdirs

The workdirs are the rows that name a repository or a plain directory, and the
panel draws them in the order the workspace file keeps them in. A workdir is
picked up by its heading and put down in another place, and the heading under
the pointer says where it lands: the upper half of a heading is the place
above that workdir and the lower half is the place below it. The line is
drawn at the top of the heading that will be under the carried workdir, and
the carried workdir stays where it is, dimmed, until it is put down.

**The filesystem root is not a workdir.** It holds every other directory
rather than being one of them, and it is where an application opened from the
desktop starts, so it was offered as a workdir on every launch and kept in the
workspace file: it came back after it was removed, because the file still
named it. It is not opened now -- `core::navigation::open_directory` refuses
it, `restore_roots` leaves it out of the panel, and the next save drops it
from the file. Two tests pin it: `the_filesystem_root_is_not_a_workdir` in
`core/src/navigation/tests.rs` and
`the_filesystem_root_is_not_restored_as_a_workdir` in `app/src/app_tests.rs`.

**Startup selection.** A saved checkout wins if it is available. Otherwise
Muster selects the launch directory if usable, then Home if available.
Launching from an archived worktree does not unarchive it. A missing
saved root keeps its place without becoming the shell's working directory.

**The home workdir is where the panel starts.** It does not move, and nothing
is put above it, so the workdir directly below it cannot move up either. That
is the same rule Legacy drew as *Home is always the first workdir*, and it is
the reason `Navigation::home_index` exists: the panel's order has a first
place that is not a choice.

A move is **one gesture and one state**: the drag carries either a terminal or
a workdir (`SidebarDragKind`), and the drop says where it lands
(`SidebarDropTarget`). The workdir's menu does not move it: the panel's order
is the drag's, and the menu holds what the workdir can be asked for.

Three rules the rows depend on, each pinned by a test:

- **A workdir moves to the place it is dropped on.**
  `a_workdir_row_is_dragged_to_another_place_in_the_panel` in
  `app/src/sidebar_tests.rs`.
- **The workdir's menu does not move it.**
  `the_workdir_menu_does_not_move_the_workdir` in `app/src/sidebar_tests.rs`.
- **The home workdir stays where the panel starts.**
  `the_home_workdir_stays_where_the_panel_starts` in
  `app/src/sidebar_tests.rs`, and `the_home_workdir_is_where_the_panel_starts`
  in `app/src/navigation.rs`.
- **The order is the file's order.** `persistent_state` writes the roots in the
  panel's order and `restore_navigation` reads them back in it, so the next
  launch draws the workdirs where they were left.
  `the_panel_order_is_the_order_the_workspace_file_keeps` in
  `app/src/navigation.rs`.

## The worktree's own removal

An open or folded review draft blocks archive, deletion and removing the
owning repository from the panel. Finish or cancel it first. If the
file was reverted or the checkout is gone, Commands → Discard review
draft… names the file and asks for confirmation. Cancel
keeps the draft. Discarding it never removes the checkout. A worktree
already missing from disk requires explicit consent to discard its draft
when hiding the registration. Cancel preserves the draft.

If a linked worktree disappears outside Muster, the sidebar still shows
its running sessions and edited files. Selecting an edited row restores
the in-memory buffer without reading the missing path. It cannot open a
new shell or another file there. Hiding the missing checkout rechecks for
unsaved files at confirmation. Restore the directory and save, or explicitly
discard those edits before hiding the checkout. Hiding leaves the Git
registration and branch intact.

The dialog that deletes a worktree is a conversation with Git: it reads what
the worktree holds, asks about what would be lost, and only then asks Git to
remove it. What Git will not do on its own is part of that conversation.

**A worktree that holds a submodule is still removable.** Git keeps a linked
worktree's submodule clones in that worktree's own Git directory, and refuses
to remove the worktree while they are there — `fatal: working trees containing
submodules cannot be moved or removed` — even when the worktree has nothing
uncommitted. The removal is therefore forced when the preview found
submodules, the same force the uncommitted-files case uses, and the dialog
says what the worktree holds before it asks.

The submodule belongs to that worktree: its checkout lives inside the
worktree and Git keeps a clone of it beside it, so both go when the worktree
goes. The repository keeps its own clone, and a submodule with work in it is
the parent's dirty file, so it is asked about like any other uncommitted file.

The rules it depends on, each pinned by a test:

- **A worktree holding a submodule is removed.**
  `a_worktree_holding_a_submodule_is_removed` in `core/src/navigation/tests.rs`.
- **The dialog says what the worktree holds, and the deletion goes through.**
  `a_worktree_holding_a_submodule_is_deleted` in `app/src/sidebar_tests.rs`.

## The view the pane is on

The centre pane shows one terminal, preview or diff. Within each workdir,
the sidebar and item breadcrumb interleave them in opening order. A terminal
reserves its position when requested, not when the shell responds. Manual
terminal reordering is still available. Selecting a view never reorders it.
Open file from a diff keeps both destinations. The same path in another
worktree is independent. All changes has a separate slot and retains its
comparison picker.

Each workdir has one temporary Files row and one temporary Changes row.
A single click reuses that kind's italic row in place. Reading, scrolling,
selecting and copying leave it temporary. Double-clicking the entry in the
inspector or sidebar, or using Cmd/Ctrl-click, keeps it open. Editing a
document or starting a note keeps the corresponding row even after undo,
discard or cancel. Terminals and All changes never use a temporary slot.
An existing kept destination is selected without consuming a preview.
A row's × closes only that view. Closing an edited file asks about that
file even in the background. Switching to a terminal keeps the rows.
Returning to an editor or retained patch restores scroll and selection.
An explicit note jump instead reveals the saved range after loading the
patch. Grouped paths
prefer the marked note if present. The inspector addresses notes by ID.

Views are local to the window. The app rereads files before reusing up to
eight clean text editors. Unsaved buffers are separate from that cache
and survive clean editor eviction. Pictures and discarded edits are not
reused. Up to six inactive patch viewers share a 32 MiB source
budget. After eviction or a patch revision change, a surviving source
line can still anchor the viewport. A changed file does not inherit an
old selection. See the [navigation checks](native-validation.md#navigation-and-focus).

## A delimited file read as a table

A `.csv`, `.tsv` or `.psv` file has two readings, the way a Markdown file has:
**its source**, which is what a person edits, and **its table**, which is what
the file is. The table is parsed from the text the file holds, so the two views
are one document and a save rebuilds the table from the text that was saved.

`core/src/csv.rs` is the reading, and it is in `core` because no window needs
it: RFC 4180 quotes, a doubled quote, a line break inside a quoted field, and a
delimiter that `.tsv` and `.psv` state by their extension while `.csv` is
detected from the first 20 logical records, including quoted line breaks.
A final quoted empty field counts as a record; a trailing blank line does not.
A reading retains at most `MAX_ROWS` and
says how many records the file holds; a comparison stops at `MAX_DIFF_ROWS`,
because aligning two tables costs the product of their lengths.

The grid in `app/src/table.rs` keeps the header in place while records
scroll below it. It samples the header and first 200 records per column,
remeasuring on font changes. It builds only the rows and columns near the
viewport, including for comparisons. With the preview focused, arrows
scroll on either axis, Page Up and Page Down overlap by one row, and Home
and End reach the first and last rows. Source preserves multiline and
long values that the preview abbreviates.

The header shares the column layout with every visible record. At the
default font size the rows are 26 px high. A complete column with 2–200
rows can align numeric values to the right; padded identifiers like
`001`, mixed or partial columns and uncertain formats stay left. Values
are not reformatted. A comparison reports truncation even if the parser
already applied the 5,000-record limit before comparison.

**A change of a delimited file is read both ways too.** The diff already holds
the whole text of both sides, so the two tables are parsed from what Git
compared and never from the checkout a second time. The patch stays the reading
the pane opens on, and a strip above it offers the other one.

Three rules it depends on, each pinned by a test:

- **A delimited file opens as its table, and its source is one click away.**
  `a_delimited_file_opens_as_its_table_and_reads_as_source_on_request` in
  `app/src/inspector_tests.rs`.
- **A delimited file's change is read as a table and as its patch.**
  `a_delimited_files_change_is_read_as_a_table_and_as_its_patch` in
  `app/src/inspector_tests.rs`.
- **A cell wears the colour of what it holds**, in each of the three dialects.
  `a_delimited_file_is_painted_with_the_cells_it_holds` in `app/src/theme.rs`.

The grammar is `vendor/tree-sitter-csv-1.2.0`, registered per dialect in
`theme::install` and hash-pinned by `scripts/patched-csv.mjs`. The published
crate's binding asks for a parser runtime older than the one this workspace
links, so the vendored copy carries a binding written against
`tree-sitter-language`; `vendor/tree-sitter-csv-1.2.0/PATCHES.md` says so.

## The file tree

Cmd-click and Ctrl-click on a file stay in Muster. Files opens the
document; Changes opens the diff. They are separate workdir items even
when the relative path is identical. Reopening either selects the existing
item. A folder still toggles its tree branch.

Right-click a file or folder for Copy relative path, Copy absolute path
or Open externally. Copies use the path in the selected checkout, including
the destination of a rename. They do not require the target to exist.
Deleted changes disable external opening. For a live entry the existing
checkout validation runs before the OS handles the path. Failures appear
in the inspector. No editor preference is required.

`app/src/inspector.rs` owns the Files tree: a scrolling box with a window of
fixed-height rows built either side of the top and the rest of the tree accounted
for as space above and below, so the scrollbar belongs to the tree, not the window.
It is deliberately **not** `gpui::uniform_list`: that does not publish where it is
scrolled to, and the folder stack drawn over the rows it names is exactly that number.
`ScrollHandle::offset()` is.

The tree draws at least 64 rows when available. On tall displays the
batch grows to cover the viewport, partial rows and scroll overscan.
The widest row sets the horizontal scroll extent even when off screen.
Shorter rows use their own measured width so an unrelated long name cannot
push their Git counts away. Below 260 px, pinned and ordinary rows use
the same compact gaps. Full filenames remain reachable by scrolling.

Settings → Interface → Sticky folder rows controls the folder overlay.
The tree reads it at startup and after successful Apply. Turning it off
keeps the same scroll position and row spacing. Cancel and failed saves
do not change the overlay.

Three rules the tree depends on, each pinned by a test:

- Opening a folder opens it **inside** the tree that is already open. A listing arriving
  used to clear every other expansion in the checkout, which collapsed everything above
  the folder being opened.
- Collapsing a folder forgets its **whole subtree** — listings, pending reads and
  failures — and `within` is what keeps a sibling like `src-tauri` out of it.
- Every row is `flex_none`. A flex column will shrink its children to fit, and the rows
  then stood 21 pixels apart in a tree that scrolls by 26.

Changes also lists saved review notes for the active checkout, including
outdated ones. The header counts saved notes and those included by the
current outdated-note policy, not delivery confirmations. The active Files
or Changes segment has a filled 24 px selection. Counts above 999 show
as 999+ with the exact count in the tooltip. Changes rows keep the file
icon, Git marker and available line counts on a single 26 px line. When
basenames repeat, a secondary label shows the differing directory suffix.
The tooltip carries the full path, previous path for a rename and exact
known totals, even when the row is narrow. A stacked column keeps at least
120 px for each panel, including when restoring a split in a smaller window.
Below 220 px of height, filenames and directories share a row in Git order.
The Notes header includes the saved and included counts. Collapsing notes
restores the file list; reopening them scrolls the notes into view.

The Changes footer offers Open review when the matching checkout has no
open diff. Copy review copies Markdown and completes only included saved versions. It is unavailable while busy or when there are no included notes.
Choosing a note opens the file's
diff; it does not export or complete notes. The inline composer identifies
unsaved text as a draft.

## The document pane

The header pairs Preview and Source for Markdown and SVG, or Table and
Source for delimited files. Unsaved edits disable the stale preview.
The active control returns focus to its view. The filename takes priority
over its directory; the tooltip retains the path. On narrow panes the
controls wrap rather than covering the title or close action.

Markdown uses a centered reading column up to 48 rem wide. A checkerboard
behind SVG and raster artwork exposes transparent pixels. Only an SVG
has editable source; a raster image does not offer that action.
A table reports displayed records and columns; truncated reads also say how
many records exist. Hovering a preview row highlights it across columns.
Diff rows keep their change colors instead.

**Saving.** Cmd/Ctrl-S saves the current file. Shift is not a save modifier.
Plain Escape discards edits only with focus in the editor itself. Escape
from the sidebar or a dialog does not discard the document, and the
terminal focus shortcut cannot cancel edits. Ordinary navigation never
writes or discards an edit. Each draft belongs to a checkout and relative
path. Reopening restores its editor rather than reading over it. An
in-flight save or format holds navigation until it finishes. Newer edits
remain in memory. Closing an edited file offers Cancel, Save and Discard.
Closing the window or quitting lists all pending paths, including those
in other worktrees. Multiple files offer Cancel, Save all and Discard all.
Save all covers the text confirmed in the dialog. If you keep typing
while another file saves, Muster asks again before writing the changed
editor. Undoing back to the saved version needs no write.
Writes are sequential, not transactional: on a failure the app stays
open with unsaved work intact. Earlier successful writes remain on disk.
If a file moved, Muster does not recreate the old path. Restoring the
original file there lets you retry against the original baseline.
The window does not persist drafts across a crash. A close or failed
write is not permission to overwrite a changed disk file.

- A **save compares before replacing**. `core::files::write_preview` compares
  against the text the document was opened with and rechecks target identity and
  bytes just before rename; a detected change is refused, but POSIX rename leaves
  a narrow race with a non-cooperating writer, so this is not an unconditional
  compare-and-swap guarantee. A pre-publication failure leaves the original in
  place. If directory sync fails after rename, the bytes are already visible but
  durability is uncertain: the pane keeps the draft/intent, updates its baseline,
  and offers a retry rather than navigating. A read-only file is refused because
  replacing it needs the directory's write access and would otherwise undo its bit.
- **A draft is edited in its source.** The reading is a parse of the text as it
  was read, so drawing it while the editor holds another one shows a document
  that is no longer there. The reading is rebuilt from the saved text, which is
  why a save and a new parse are one step rather than two.
- **Dirty is a comparison, not an event.** `refresh_document_draft` asks the
  editor's rope against the loaded text, so an undo back to what the file holds
  ends the draft instead of leaving a state a draft can be stuck in.

The editor and diff use the same automatic grammar mapping.
`.json5` uses the existing JSON grammar and `.less` uses CSS for
highlighting. Formatting still uses the specific JSON5 or Less parser.
`.mkd` has the same Markdown reading and source highlighting as `.md`.

**A file is read as a document and edited as its source.** A Markdown file opens
as its reading, the toolkit's own text view, and an SVG file opens as the
drawing it is; both are one toggle away from the source they were read from,
and the toggle is the header's. The reading is built from the text the file
holds, so the two views are one document and not two reads of it, and a save
rebuilds it from the text that was saved. A drawing has no caret, so the
keyboard goes with the region that holds it rather than with the editor behind
it. `an_svg_file_opens_as_its_drawing_and_reads_as_source_on_request` in
`app/src/inspector_tests.rs` pins it.

A Markdown preview reads each local picture once per visit. Switching
documents releases the image data and clears failed lookups. Returning
reuses the retained text view and checks the linked files again. A saved
Markdown edit gets a fresh media store for the new set of references.
Scrolling and redrawing do not poll the filesystem.

Long document names elide in the middle to keep their extension. The path
loses its leading directories first. The language chooser shows up to eight
whole rows and an explicit empty state when a query has no matches.

**The header's icon copies the file's path.** The name in the header is a name
inside the checkout, and the path a person pastes into a terminal or a message is
the file's own path on the disk, so that is what the icon beside the name puts on
the clipboard and what its tooltip names. It is drawn beside the name and not at
the end of the header, and it is the one control in the header that is only an
icon. `the_document_header_copies_the_files_path` in
`app/src/inspector_tests.rs` pins it.

**The caret is drawn, and it takes a frame to say so.** The toolkit's editor
paints its caret only once it has been told it is focused, and that answer comes
with a frame's report of what holds the keyboard. A reading built in the frame
that focuses it never hears about it — that frame's report is made before the
reading's own listener is live — so the document opens with no cursor in it. The
keyboard is therefore asked for at the end of the cycle, where the next frame's
report can carry it: `focus_visible_after_this_frame`.
`the_open_document_draws_its_caret` in `app/src/inspector_tests.rs` pins it.

**A document gives up its pictures when it goes.** The toolkit decodes a
picture through the application's asset system, and that system keeps what it
decoded until something retires it, so a document that is replaced or closed
has to give up the pictures it was showing: the raster preview the pane draws
directly, the SVG drawing it reads as, and the pictures its reading names.
Two pictures with the same bytes are one entry, so the retirement is a claim
and not an eviction: the entry goes when the last document holding those
bytes lets go, and not before, so a document never takes a picture away from
another one that is still showing it. `app/src/document/assets.rs` owns the
claims, and `clear_document` is where they are given up.

The rules it depends on, each pinned by a test in
`app/src/inspector_tests.rs`:

- **A closed document gives up the picture it was showing.**
  `a_closed_document_gives_up_the_picture_it_was_showing`,
  `a_closed_document_gives_up_the_drawing_it_was_showing` and
  `a_closed_document_gives_up_the_pictures_it_named`.
- **A read that answers after its document is gone publishes nothing.**
  `a_read_that_answers_after_its_document_is_gone_publishes_nothing`.
- **A picture another window is showing is not retired with the first one.**
  `a_picture_another_window_is_showing_is_not_retired_with_the_first`.

## What the diff is measured from

A change set has two origins, and the diff view says which one it is showing.
**The default branch** — the chooser's first row is that branch's own name, so
`main` — is the merge base with it: every commit the checkout holds above that
base, and what is on disk on top of them. **On disk** — what `git status`
reports — is the files on disk against the last commit. **Staged** — what
`git diff --cached` reports — is the files in the index against the last
commit: the changes the next commit will contain.

**Staged is the index and not the file on disk.** A file that was staged and
then edited again is two changes in one file, and this origin is the one that
was staged: the edit that came after it belongs to the working tree's change
set. Its new side is therefore the blob the index holds, and nothing is copied
out of the checkout to produce it — the index is not a path that can be pointed
somewhere else.

**Any other branch** is the same answer measured from that branch's own
merge base, and the chooser offers the repository's own branches after the
answers it has always offered. A repository with many branches has more of them
than a menu has room for, so the menu takes a query and answers with the branch
it names. The branches are the repository's own shape — `Repo::branches`, read
by the discovery with `git for-each-ref` — so every checkout of a repository
reads the same list, and the default branch is not among them: it is the first
row.

The title bar's crumb is the chooser. When the whole change set is open, the bar
offers a searchable chooser showing only the selected comparison base.
**That chooser is a crumb of the bar and nothing else**: it
wears the crumb's own button and opens the bar's own searchable menu, so it
holds the line's one open name and opening it closes the other crumbs. The diff
header has no chooser of its own: the comparison is named in the title bar, and
the crumb that names it is where it is chosen. The worktree crumb already names
the current checkout, so the base crumb does not repeat it. The Changes panel
has no origin chooser either. The crumb is the one control that updates the
window-wide origin.

A row is the branch's own name and nothing else. The menu is wider than the
crumb that opens it, so long branch names are easier to read.

The diff header names the two sides as `All changes · main ← feature`, or
`All changes · On disk` for the files on disk and `All changes · Staged` for
the index. A detached HEAD names the commit it is on, and a checkout whose
status has not been read says `All changes`.

The origin is the **window's**, not the pane's. The change list in the sidebar,
the figures on a workdir row and the diff itself are one answer, so they are
read against the same base; read apart, they are three answers to three
questions about two different change sets.

A named branch belongs to one repository, so it is resolved in each checkout's
own: a repository that holds no branch by that name has no base to offer, and
its change set is measured from its own default branch. The chooser is drawn
for one checkout, so it shows the origin that checkout is measured against, and
never a branch it does not hold.

Choosing another origin asks for the change set again rather than changing what
is on screen: the answers that arrive replace the ones they were read against, and
the ones on screen stay until then. A read that was asked for the other origin
answers about another change set, so it is dropped rather than drawn.

A note written against one origin is written against the other's lines, so it
goes stale when the origin changes — that is what the diff's own "outdated"
answer is for. A review of the files on disk says so: the exported Markdown
names `on disk` rather than a branch range, and a review of the index names
`staged`, because a file that named a range about either would be naming
another change set. A review measured from another branch names that branch, so
the file names the change set it is about.

The rules it depends on, each pinned by a test:

- **The working tree's origin is `git status` and nothing else.** A file it does
  not mention has no uncommitted change, and the commits above the base belong to
  the other origin's change set.
  `the_working_tree_origin_is_what_git_status_reports_and_is_measured_from_head`
  in `core/src/navigation/tests.rs` pins it.
- **The staged origin is the index and not the file on disk.**
  `the_staged_origin_is_the_index_against_the_last_commit` and
  `a_staged_change_is_read_from_the_index_and_not_from_the_file_on_disk` in
  `core/src/navigation/tests.rs` pin it, and
  `the_staged_origin_names_the_index_against_the_last_commit` in
  `app/src/inspector_tests.rs` pins what the pane says about it.
- **A review names the change set it is about.**
  `a_review_names_the_change_set_it_is_about` in
  `app/src/inspector_tests.rs` pins it.
- **The chooser asks for another change set.**
  `the_diff_origin_chooser_asks_for_another_change_set` in
  `app/src/inspector_tests.rs` pins it.
- **The diff header names both sides.**
  `the_change_set_names_what_it_is_compared` in `app/src/inspector_tests.rs`.
- **The title bar can choose the comparison base, as a crumb of the bar.**
  `the_titlebar_can_choose_the_diff_origin` in `app/src/inspector_tests.rs`,
  and `a_crumb_wears_the_glyph_of_the_row_it_names` in
  `app/src/titlebar_tests.rs` for the glyph it wears.
- **How far the branch is above the default branch is a fact about the commits.**
  It is counted from the merge base with the default branch in every origin,
  because it is not a statement about what the changes are measured from. A
  branch with no common ancestor with the default branch has no merge base to
  count from, so the count is unknown there rather than a number.
- **A named branch is measured from its own merge base.** A repository that
  holds no branch by that name has no base to offer, so its change set is
  measured from its own default branch.
  `a_named_branch_is_measured_from_its_own_merge_base` in
  `core/src/navigation/tests.rs` pins it.
- **The repository lists the branches a change set can be measured against.**
  `a_repository_lists_its_local_branches` in
  `core/src/navigation/tests.rs` pins it.
- **The chooser offers the current answers first and the repository's branches
  after them, and the menu takes a query.**
  `the_origin_chooser_offers_the_repositories_branches_after_the_current_rows`
  and `the_origin_chooser_searches_the_branches_it_offers` in
  `app/src/inspector_tests.rs` pin them.
- **The menu is wider than the control that opens it.** A menu as wide as its
  control would cut a long branch name to the control's width, so the title bar's
  crumb opens the bar's own 288px panel rather than a menu of its own.
  `the_origin_chooser_opens_a_menu_wider_than_its_control` in
  `app/src/inspector_tests.rs` pins it.

## The diff's own header, and the reader's place

A patch can be longer than the pane, and the file's header row is what says
which file the lines under it belong to. **The header stays at the top of the
pane** while the rows of its file scroll under it: it is pinned over them, and
it is the same row — the same letter, the same path and the same counts. The
pinned copy is a second element, so it is named apart from the row in the
list: two elements with one id are one ambiguous target. **A namespace, not a
suffix**: a suffix is a name a file can have, so the copy of `a.rs` and the
row of `a.rs-pinned` would be one id.

The individual diff title and both versions of each file header offer
the path menu. Their copy buttons copy a checkout-relative path without
opening or folding the file. The document header still copies an absolute
path. All changes has no single path of its own.

Each file header in All changes, including its pinned copy, has a **Viewed**
checkbox. Checking it folds the file. Reopening keeps the check, folding
alone never adds it, and unchecking opens the file. `~/.muster/viewed-diffs.json` stores
the reviewed diff revision per worktree, comparison and path. A changed
revision or a path leaving that comparison clears the mark. This does not
stage files or create review notes.

The pinned copy is drawn over the rows, and the pointer over it is over the
copy: the wheel there scrolls the patch, and the row is the file's collapse
control, as the row in the list is. The next file's header is on its way up to
the top of the pane, and the pinned header is **lifted by the room the next one
takes**: the next header is never masked by it, and the pinned header never
takes the next header's click. The room is the copy's own measured height and
not the next header's row: that row carries the notices and the notes under
it, which the copy does not draw, and a copy lifted by that row leaves a gap.

Opening a file does not move what the reader was reading. The patch of a file
is read when the file is opened, and it lands in the list under the reader: the
rows are spliced, and the row that was at the top of the viewport — with the
reader's place inside it — is put back, so the diff does not go back to its
first row and does not jump a row's height either. A patch that arrives under
the reader does not scroll to the reviewer's selection either: the selection is
the reader's own, and it stays where it is.

**Context between changes.** An omitted block has arrows to reveal up to
20 lines from either available end. Click the count to open the whole gap.
Show all unchanged lines and Collapse unchanged lines in the toolbar affect
loaded files without opening closed files. Source still opens the file.
The viewer anchors reflow to the visible source row when it remains visible.

Context comes from the two captured sides of the selected comparison. If
the snapshots are absent, inconsistent or over the patch limits, keep the
original Git view. Revealed lines can be read, selected and copied. Only
lines from the original Git hunks have comment handles, and revealing
context never extends a review anchor across a hunk boundary.

**The reader's place is a file's own name and the source line it shows**, and
not the place of either in the list: the place of a file in the list is not the
file, and a patch that reorders its files or drops one of them renumbers the
files that are left. A row that shows source lines is named by the source line
it shows, and that line is asked for before the row's own place in the file: a
code row's place is a pair index, which a newer patch of the same file
renumbers when it supplies a different window of it.

A file's header opens the file itself. The header row carries a button that
opens that file in the document pane, so the source can be read beside the
change without leaving the diff. What decides it is whether the file is still
on disk: a change that removed the file has nothing behind the path, so the
button is not drawn for it.

The rules it depends on, each pinned by a test:

- **The header of the file being read stays at the top of the pane.**
  `the_header_of_the_file_being_read_stays_at_the_top` in `app/src/app_tests.rs`
  pins it.
- **Opening a file does not move the reader.**
  `opening_a_file_does_not_move_the_reader` in `app/src/app_tests.rs` pins it.
- **The pinned header steps aside for the next one.**
  `the_pinned_header_steps_aside_for_the_next_header` in `app/src/app_tests.rs`
  pins it.
- **The pinned header scrolls the patch and folds its file.**
  `the_pinned_header_scrolls_the_patch_and_folds_its_file` in
  `app/src/app_tests.rs` pins it.
- **A patch that reorders its files keeps the reader's place.**
  `a_patch_that_reorders_its_files_keeps_the_readers_place` in
  `app/src/app_tests.rs` pins it.
- **A newer patch keeps the reader on the same source line.**
  `a_newer_patch_keeps_the_reader_on_the_same_source_line` in
  `app/src/app_tests.rs` pins it.
- **A change set's header opens the file in the editor.**
  `a_change_set_header_opens_the_working_file_in_the_editor` in
  `app/src/inspector_tests.rs` pins it.

## The review composer

`app/src/diff/comment_lane.rs` owns the pointer gesture. Hovering a row
reveals **+** in a fixed-width column. A click opens a one-line note.
During a drag the toolbar previews the side and inclusive range or flags
an invalid target without inserting a card. Release on a valid source row
to open one focused composer below the last line. A release on a pinned
header, gap, card or outside the patch cancels. Holding near an edge
scrolls through valid source rows. Escape cancels an active drag before
it affects the editor. With the editor focused, Escape closes a blank new
note or an unchanged edit. If the text or range has changed, Escape or
Collapse folds the editor into a row showing the range and the first
nonblank line. Focus returns to the diff.

Click Resume or press Option+Return (Alt+Enter) with the matching diff
focused to restore the same input, caret and range. While folded, a draft
cannot be resized, replaced by another note or filled with a suggestion.
Cancel in the open editor discards the draft. Switching files or closing
the diff keeps the single draft in window memory; closing the window
does not persist it. Only saved notes contribute to review output.

A drag that begins in code selects text, even across the comment column.
The toolkit owns source and line selection, including Copy and Select All.
The comment highlight is a decoration, never the clipboard selection.
With the diff focused, use Shift+Up/Down to select lines and Option+Return
(Alt+Enter) to start a comment when no draft is folded.

The editor starts at three lines, grows to six and caps its width at 680 px.
Editing replaces the saved card in the diff until Save or Cancel. Review output
still uses the saved version. Click + to adjust the nearer endpoint (the
first on a tie), or drag either handle. The range popover shows both line
numbers. Its arrows, keyboard steps and handle drags cannot swap sides or
cross the other endpoint. An explicit + click on a removed line above
an addition can still select the removed block. Escape closes the range
popover before it affects the draft. In the field, Ctrl+Alt+Up/Down moves the start;
add Shift to move the end. Plain Return inserts a newline. The platform
modifier+Return saves before the field can insert a newline.

Outside a drag the comparison toolbar shows file count and only the line
totals known for every displayed file. Previous and Next identify the
current saved card with a chevron and cycle through notes in loaded
patches without replacing the line selection or opening unrelated files.
They are disabled while composing. The comparison origin remains a
searchable title-bar control, not a second selector in the toolbar.

A comment has one file, comparison, loaded hunk and side. Context carries
both source numbers. An initial drag cannot cross a replacement. To move
a draft from an addition to the removed block above it, move the start
explicitly onto a deletion. The end becomes the last contiguous deletion
in that block. Old lines still export as negative numbers, for example
`-3` for old line 3; new line 3 exports as `3`.

- The input and its original attachment stay in place as the range changes.
  A single-line handle extends in either direction. A second + above the
  range moves the start; one below moves the end. The label previews
  the adjustment, but the draft excerpt changes only on a valid release.
  Editing a saved note changes only its draft until Save.
- Save captures the adjusted source excerpt and its hash. Cancel restores
  the preceding mark. Removing or completing a note removes its mark.
  The 8 KiB excerpt limit counts UTF-8 bytes including intervening newlines.
- Folding the file, changing the source or losing window activation cancels
  an in-progress gesture. A stale draft keeps its text, but cannot write a
  new range onto a different patch. A saved note whose original lines have
  disappeared still permits text-only edits with its original excerpt.
  A changed or missing line anywhere in a range makes the note outdated.
  Accept current lines refreshes the whole excerpt and its hash, and is
  unavailable if the lines are missing. After Copy or file export, an
  open prose edit on a missing anchor saves as a new outdated note.
  Suggest code requires the current source to match the entire excerpt.
- **A saved note has Edit, Copy and Delete icons on its header row.** Each
  has a tooltip and a screen-reader label. The pencil opens the composer with
  the saved text and range. Copy leaves the note in place and copies its
  Markdown section: a `##` heading with the file path, then the captured code
  with its language and signed line range, then the quoted comment. It includes
  no review metadata.
  An outdated note still copies, with a notification that its anchor changed.
  The cross asks first. The dialog identifies the note by file, side and
  range and belongs to the window (`review.delete_confirmation`).

**The diff's primary action is Copy.** The menu offers Copy review and Save as Markdown file. Both use the same Markdown, include outdated notes only on request and disable repeat invocation while busy. The toolbar explains when there are no eligible notes.

Saving a comment leaves a pending note in memory. Before copying or
saving Markdown, Muster checks all eligible anchors against fresh patches
from the selected comparison, including unopened and folded files.
Missing or changed excerpts are excluded unless explicitly included.
An error aborts the export. An empty result leaves the clipboard alone.
A successful copy or file export completes only the captured snapshots still present and unchanged. Drafts, excluded notes and later edits survive. An edit of a completed note becomes a new draft. Failed operations do not complete notes.

**Comment or suggested replacement.** A comment asks for a change in
prose. Suggest code in an empty comment, or Suggest changes in the header,
starts a replacement using the anchored lines, not a clipboard selection.
The code follows a range adjustment only until the first manual change.
Later similarity to the selected lines does not restart automatic updates.
Use comment clears the untouched seed but keeps edited
text. Empty or unchanged replacements cannot be saved. Saving adds the
proposal to the review. It neither edits the file nor sends a message.

Comments are quoted. Even a blank source line has a code fence with its
line number, negative on the removed side. A suggestion includes the
original excerpt and a separate `suggestion` fence labelled with the side
and line range. Replacement whitespace is preserved. A comment and a
replacement with identical text are distinct snapshots.

## Terminal images

`app/src/terminal/graphics.rs` owns bounded Kitty graphics transfers and placements.
Decode PNG/RGB/RGBA (and bounded zlib) on the PTY reader, never in a render pass.
`graphics_handler.rs` forwards VT operations unchanged and observes real scrolling,
including full history and scroll regions; history growth is not a scroll counter.
Unicode placeholders use the parser's actual cells, raw foreground/underline IDs and
protocol diacritics, not font glyphs or theme colours. The painter clips shared raster
buffers and releases atlas entries on deletion, invisibility and view release.
Clearing scrollback clips only the historical rows of a classic placement;
clearing the screen preserves rows that are already in history. Aborted
and oversized uploads release their payload without waiting for a final chunk.
Classic placements are invalidated on resize so a TUI redraws rather than retaining
an incorrect reflow anchor. Never modify the hash-pinned parser for graphics.

`sync_updates.rs` holds bounded raw synchronized updates so VT and graphics commands
are applied in the same order. The status worker flushes expired updates and reader
exit flushes the tail. Graphics never reads paths or shared memory named by output.
Pi's explicit `PI_IMAGE_PROTOCOL=kitty` default is child environment only, respects
configured values and does not change `TERM_PROGRAM=Muster` or spoof a Kitty identity.

## The links in the terminal

Legacy drew the paths and the addresses a terminal printed as links: hovering
one underlined it, and ctrl+click opened it. The click is what came back.

**The modifier is the whole gesture.** Ctrl+click, or cmd+click on macOS, and
nothing else: a plain click on a path stays a click that selects nothing.
Terminal output is not the person's own text, so nothing in a build log opens a
browser on its own. A click a program asked for -- a terminal in mouse-reporting
mode -- is the program's, and no link is offered.

**A path is read the way the shell reads it.** A bare name is the file where
the shell is sitting, because an `ls` prints `LICENSE` with no directory on it,
and the shell's own directory is the operating system's answer rather than the
checkout's. An absolute spelling is what it says it is. The name is then
resolved through the checkout the terminal belongs to, and only a file that
checkout holds is opened: a path that leaves it names nothing here, and the
pane does not move.

**A page is the browser's.** An address names a page rather than a file, so it
is its own evidence: it is offered from the text itself and nothing is asked
about the disk. Only `http` and `https` are accepted. Matching closing
brackets and parentheses belong to the link, including an IPv6 host's
closing bracket. Sentence punctuation and an outer wrapper are not clickable.

The rules it depends on, each pinned by a test:

- `a_control_click_on_a_page_offers_it`, `a_control_click_on_a_path_offers_it`
  and `a_control_click_on_a_word_offers_nothing` in
  `app/src/terminal/view.rs`.
- `a_printed_name_is_read_against_the_shells_directory` in
  `core/src/files.rs`.
- `a_path_the_terminal_printed_opens_the_file_in_the_preview` in
  `app/src/app_tests.rs`.

## The Pi integration

Muster monitors Pi running in its terminals.
**What Pi says.** Pi reports through two escape sequences, and they are not
the same claim. OSC 7501 is Pi's own: it names a state, and it is the only
thing that can say *which* state. OSC 9;4 is the progress indicator every
terminal understands, and it can only say that something is running. So an
explicit state wins over the progress, and the progress is what is left when Pi
has said nothing more precise. The payload is bounded: a status longer than
4096 characters, a field that is not one of the four, a field named twice or a
malformed message is refused whole, because half a status is not a status.

**The handshake.** Pi asks `OSC 7501;?`, and the answer is the same question
back. Without it Pi keeps its state to itself. The reply is bounded per
session, because a program that keeps asking is not a program asking once.

**What may be believed.** A terminal's output is not Pi's output: another
program in front of the shell can print whatever it likes. What says a report
came from Pi is that the operating system names Pi as the process in front of
the shell, so that is the only thing a report is believed against -- and a
report is forgotten the moment the OS says something else is in front, or the
moment the shell runs something else. The panel's own list of terminals cannot
answer this, which is why the OS is asked.

**What the row says.** A verified Pi session shows Working, Blocked, Done
or Failed beside its name. Only Working spins. Blocked is a static warning,
not a guess about the question or permission involved. Idle, unknown and
unrelated foreground processes get no Pi badge. A folded worktree counts
blocked Pi sessions in its accessible name and tooltip. At narrower widths
the row uses a question glyph with the count, then omits the badge if the
branch and Git controls would no longer fit. Closing sessions and unavailable
worktrees contribute nothing.

**Review output is manual.** Copy or save Markdown. Pi's sidebar status and worktree protection are independent of review output.
any other shape this build cannot read. No compatibility reader or migration is
kept.

**A worktree Pi is working in.** A live Pi process whose directory is inside a
worktree keeps that worktree from being archived or deleted, even when the
terminal it runs in belongs to another worktree. The *directory* fails closed:
a process whose directory the operating system will not name protects the
worktree it might be in. The *identity* does not: a process the OS will not
name is not counted as Pi at all, which is what the parked app does too and is
not changed here.

**Following the shell.** Only an idle shell's directory can move its row between registered worktrees. The process, scrollback and window stay where they are. Ambiguous roots and unknown nested repositories never cause a move. An older observation cannot override a manual move. The setting offers Off or Shell directory. Worktree protection still checks terminal activity and Pi.

## Creating a worktree

New directory previews the task name under the primary checkout's
`.worktrees` directory. It uses the same normalization as creation and
updates even after the branch name has been edited independently. Rest
the pointer on the preview to see the full path. This preview does not
create directories or confirm that Git can use them. Invalid task names
show an explanation instead of a path. While Git is creating the worktree,
the inputs and Cancel are disabled.

## Dialogs, menus and dismissible notices

The create and removal dialogs identify the repository, branch and
destination. Long descriptions and errors scroll independently of the
footer. Confirmations focus Cancel first and keep the decision buttons
visible. Terminal menus group rename, ordering, worktree moves and close.
Destinations are collected when opening the menu, not on every sidebar
frame. A command from the old menu cannot act on a moved or closing
session. Moving the row does not change the shell's working directory.

In-app notices keep a separate dismiss action for each message. Long
text scrolls within its own notice. Pointer dismissal leaves terminal
input alone; keyboard dismissal moves focus before removing the button.
These are not native macOS notifications.

## The preferences panel

`app/src/settings.rs` is the panel, and the shape it draws is
`core::settings::AppSettings` — the same schema Legacy generated its dialog from,
so a preference added there is a row and a closure rather than a branch in a
template.

Four rules govern how the panel applies changes:

- **It is a draft, and nothing reaches the file until Apply.** That is what makes
  Cancel possible, and it is why a size somebody is still typing is never a size
  anything is drawn at. The draft is built whole on every open.
- **The four sizes live in their fields, not in the model.** A toggle and a select
  report their change; a number field is a person mid-thought. The range is applied
  when the draft is written, and the clamped number is written back into the field,
  so the panel closes on what is on file rather than on what was typed.
- **A broken file opens the panel rather than stopping it.** Whoever typed it is who
  can fix it, so the fields show the defaults with the failure beside them — and
  Apply refuses, because that file is the only copy of somebody's preferences.
  Editing the draft or resetting it does not clear a file error. Apply
  rechecks the file. After a repair, cancel and reopen Settings to load it.
- **Apply checks the file before replacing it.** A changed, deleted or newly
  created file stops Apply and leaves the draft open. Cancel and reopen to
  load the current file. The check compares the exact bytes, including
  unknown keys and whitespace. A missing or whitespace-only file opens
  with defaults. The check before rename is not a filesystem lock.

### Recovering an unsupported follow mode

If the Settings error names `both` or `agent`, the file is intact but
Muster is using defaults for all preferences. Those values are no longer
accepted for `terminal.followWorktree`. Reset and Apply cannot repair it.

1. Cancel Settings and quit Muster. Back up the exact `settings.json`
   named in the error. DEV uses `~/.muster-dev/settings.json` and the
   standard profile uses `~/.muster/settings.json`. Do not copy one profile
   over the other.
2. Edit only the value of `followWorktree` inside `terminal`. Choose
   `"cd"` to follow the shell directory between registered worktrees or
   `"off"` to keep the row in place. Neither follows agent activity.
3. Save the file and restart the same profile. Check that Settings shows
   the other preferences and no error before applying further changes.
   If an error remains, check its path and message rather than deleting
   the file or resetting the workspace.

**The preferences are in four sections, and the panel is a card with a sidebar.**
The section heading stays in place as fields scroll. A bounded error area
sits above the footer with the settings path, Reset, Cancel and Apply.
Interface, Terminal, Editor and Review notes are the four sections, and the panel
draws a sidebar of them on the left and the rows of the one on screen on the
right: a card of a fixed size, where the sidebar does not change with the section
and a section with more rows than fit scrolls inside the card rather than
growing it. A section is a button, so it is reached with the keyboard as well as
with the pointer, and the section on screen wears its own surface and ink rather
than an accent bar. The section on screen is window state, like the draft, and is
never written to the file. Keyboard shortcuts stays at the foot of the
section list. Closing it returns to the same section and unsaved draft.

**Interface → Appearance** offers Automatic (Glass on eligible Macs), Glass
and Graphite. The compact workspace thumbnails are the only mode selector.
Use the pointer or keyboard to edit the draft. Automatic illustrates the system result, while Glass
illustrates the requested effect even when unavailable. The explanation
names the effective result. No desktop image is captured. The effective
mode always respects system accessibility and platform support. The `appearance` object in `settings.json` stores the
requested `mode` (`automatic`, `glass` or `graphite`) plus `terminalOpacity`,
`editorOpacity` and `diffOpacity`. Each defaults to 90% and accepts whole
percentages from 85 through 100. At 100% that pane is opaque. Graphite makes
the entire window opaque without resetting the three choices. The system
controls the blur radius.

**Apply** changes appearance in place after a successful save. A running
terminal retains its font, cursor, scrollback and grid. On restart, the
interface font preference scales rem-based text and controls relative to
the 14 px default. Fixed compact rows and the separate editor and terminal
font sizes do not track this scale. Cancel leaves the
window and file alone.

**Review notes** contains the export location and Clear cached exports.
The export folder appears below its setting, with the complete path on hover.
If the folder cannot be resolved, the warning wraps instead of truncating
the error. The right-aligned button explains why it is disabled. Keyboard shortcuts includes
the keys for commenting on selected lines and moving either range endpoint.

**Clearing the cache needs a checkout, not a diff open.** The default location
is one folder, `~/.muster/tmp/reviews`, that every checkout writes to, so which
diff is open is not what the action acts on. Clearing requires confirmation.

## The tooltip

`app/src/tooltip.rs` is the window's tooltips, and every trigger in the app
goes through its `RestingTooltip` rather than the toolkit's managed one. The
managed tooltip switches: a trigger entered while the last tooltip is still up
takes its place at once, so the wait is paid once per session rather than once
per row, and browsing the Files tree paints the path of every row the pointer
crosses. Here each trigger pays the wait — `Tooltips::rest` clears the overlay
before it asks for the next one, so nothing is inherited — and the wait itself
is the app's own `tooltip::SHOW_DELAY`, longer than the toolkit's half second
because most of these triggers are ones the pointer crosses on its way
somewhere else.

A trigger is a canvas laid over the control and a window listener it registers
as it is painted, not a hover: `Button::on_hover` is inert on a disabled
button, and a disabled button still has to say why it is disabled. The canvas is
`absolute().inset_0()` and nothing else: `size_full()` on an absolute child of
a plain element measures against a zero-height reference and lands it *below*
the control rather than over it, which only shows up on a trigger that is not a
button. The trigger
is named by its bounds, which is what makes a move from one row to the next a
new trigger rather than a switch. The window host dismisses what was up on a
press or when the pointer leaves the window, as the managed one did.
`tooltip_tests` pins the wait: `every_trigger_waits_its_own_time` on the
sidebar, `a_file_row_names_its_path_after_the_pointer_rests_on_it` on the Files
tree, and `a_disabled_row_still_names_itself` on a button that cannot be
hovered.

**A path a row names is a tooltip, not a column.** The worktree menu cut the
path beside the name so that the folder it named was half readable, and the
path is the thing a person copies into a terminal. It is the row's tooltip
now, and the row says the name alone.
