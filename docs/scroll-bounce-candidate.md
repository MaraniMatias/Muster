# The scroll candidate: the toolkit's elastic scroll is off

**Status: confirmed.** The candidate was tested by hand on `v1.6.4-rc.1` on
2026-12-12: only the rows move, nothing stretches, and scrolling never
stalls. The toolkit's elastic wrapper was the cause, and `v1.6.4` ships the
change.

This file is the record of that candidate. It says what was changed, what was
and was not checked before the change, how it was tested, and how to undo it
if the symptom comes back. Read it before touching the scroll code again.

Two candidates carried the change: `v1.6.3-rc.1` and `v1.6.4-rc.1`. The
second one carried the same one-line change on top of the work that landed on
`main` after the first one, and it is the build the test was made on.

## What is in the candidate

One line in `app/src/main.rs`, right after `gpui_kit::init(cx)`:

```rust
cx.set_reduce_motion(true);
```

It tells the toolkit to render non-essential motion statically. The effect:

- The elastic scroll wrapper around the diff, the Markdown reading, the source
  editor and the delimited-file table stops stretching their content past the
  ends and stops holding the wheel while it does.
- Animations are static too: dialogs, menus and loading spinners.

Everything else is the release's own. `v1.6.3-rc.1` was macOS only;
`v1.6.4-rc.1` adds the branch naming work and ships all four targets.

## Why

Reported on 2026-12-11: in the diff view, and with a file open in the document
pane, a fast scroll sometimes moves the whole panel instead of only the rows,
and scrolling then becomes difficult. A gentle scroll in the middle of the pane
is fine. The problem does not appear with a terminal open.

## What was checked before changing anything

- The centre pane has one vertical scroll area: the patch list. Its elastic
  wrapper and the list share one scroll handle
  (`vendor/gpui-component-0.13.0/src/diff/mod.rs`, the `ScrollBounce` at
  line 778), so they are not two scroll areas.
- The body around the diff (`app/src/app.rs`, `render`) is not scrollable.
- The sidebar and the Files/Changes panel are sibling slots, not nested inside
  the diff, in both panel layouts (`PanelLayout::Side` and `PanelLayout::Below`).
- No wheel handler moves another area. The only wheel listener in the app is
  the terminal's.
- The diff, the Markdown reading and the editor scroll through the toolkit's
  elastic wrapper (`ScrollBounce` in `gpui-base` 0.13.0; the editor through
  the input state's own overscroll engine). The terminal has its own scroll and
  does not use it. This is the one structural difference that matches the
  report.
- The cause was **not** reproduced. Temporary headless tests dispatched wheel
  events at the top and bottom edges -- one large event, and a
  `Started`/`Moved`/`Ended` flick -- and no stretch was observed. The headless
  window does not draw the panels, because it runs with an injected session.

So the candidate is a hypothesis, not a diagnosis. It is the smallest change
that turns the suspected mechanism off everywhere, so that one test answers
whether that mechanism is the cause.

## How it was tested

1. Install `v1.6.4-rc.1`. It carries the same change as `v1.6.3-rc.1`, which
   is kept for the comparison.
2. Open a diff with patches longer than the pane. Scroll fast with the
   trackpad in the middle of the pane, then at both ends.
3. Open a file, as a Markdown reading and as source. Do the same.

The expected answer was: only the rows move, nothing stretches, and scrolling
never stalls. Dialogs and menus opening without animation is expected.

**That is the answer the test gave on 2026-12-12.** The symptom was gone in
the diff and in the document pane, so the toolkit's stretch was the cause and
`v1.6.4` ships the change.

What the test did not say: whether the stretch was the whole cause or only the
part that was felt, and how the app feels without its animations. The second
one is the price of the global switch, and narrowing it is the next step.

## If it comes back: undo it

```sh
git checkout main
git revert 9c479fc          # "fix: stop the toolkit elastic scroll ..."
git push origin main
```

Then:

- The next release is `1.6.4` or `1.6.5-rc.1`: the tree already carries
  `1.6.4-rc.1` and `scripts/release.sh` refuses to prepare a version the tree
  already has.
- To take a candidate off GitHub, name it:
  `gh release delete <tag> --yes && git push origin :refs/tags/<tag>`.

What to look at next, none of it tested:

- **The pinned header.** The copy of the file header is drawn over the rows and
  is lifted when the next header arrives (`pinned_slide` in
  `vendor/gpui-component-0.13.0/src/diff/mod.rs`). A fast scroll across a file
  boundary moves that bar.
- **Who owns the wheel.** The wrapper claims the wheel in the capture phase and
  the list claims it again while painting: `gpui-base-0.13.0/src/scroll_bounce.rs`
  (`ScrollOwner`) and `src/virtual_list.rs` (`paint_scroll_claim`).
- **The input device.** Mouse wheel notches (line deltas) and trackpad pixels
  take different paths in the wrapper.
- **A screen recording of the failing scroll** tells these apart faster than
  any of the above.

## The switch stays

The global switch stays, and the elastic scroll stays off everywhere. The
elastic scroll was never liked, so there is no surface where it is worth
keeping, and the narrowing below is not planned: it exists only to describe
what preserving a behavior nobody wants would cost.

What the switch costs is the app's animations: dialogs, menus and loading
spinners are static. Bringing them back is the one thing that would need the
narrowing, and it is not free.

If the animations are ever wanted back, replace the global switch with one
that leaves them alone:

- **Diff:** add `.enabled(false)` to the `ScrollBounce` at
  `vendor/gpui-component-0.13.0/src/diff/mod.rs:778`.
- **Editor:** `InputBaseState::scroll_bounce(false)` and
  `set_scroll_bounce(false, cx)` exist in `gpui-base-0.13.0/src/input/base/state.rs`
  (line 14526), but gpui-component's `EditorState` has no passthrough. The app
  builds the state in `app/src/document.rs` (`EditorState::new(window, cx)`).
- **Markdown reading:** `TextView::scrollable(false)` removes the stretch and
  the scrollbar together (`gpui-base-0.13.0/src/text/text_view.rs`, lines
  1012-1033). A targeted option needs a change in `gpui-base`, which is not
  vendored.
- **Delimited-file table:** none. The table is the app's own grid
  (`app/src/table.rs`), drawn over a plain scroll, so it never stretched.
- **Sidebar, Files tree, terminal:** none of them. The sidebar and the Files
  tree scroll over a plain `overflow_y_scroll`, and the terminal has its own
  scroll.

Any change under `vendor/gpui-component-0.13.0` moves the hash pin: print the
tree's hash with `patchedGpuiComponentTreeSha256()` from
`scripts/patched-gpui-component.mjs` -- a three-line script that imports it is
enough -- write the value into `PATCHED_GPUI_COMPONENT_TREE_SHA256` at the top
of that file, and describe the change in the tree's `PATCHES.md`.

## How the release was made

- Version `1.6.3-rc.1`, tag `v1.6.3-rc.1`, published as a pre-release. Its two
  `.deb` assets were removed afterwards and `SHA256SUMS` was regenerated for
  the four macOS files, so its README download block names two files the
  release does not carry.
- Version `1.6.4-rc.1`, tag `v1.6.4-rc.1`, published as a pre-release with all
  four targets. It carries the same scroll change and the work that landed on
  `main` after `v1.6.3-rc.1`.
- Version `1.6.4`, tag `v1.6.4`, published as an ordinary release, so GitHub filed
  it as **Latest**. It carries the same scroll change, and the branch naming
  work that `v1.6.4-rc.1` carried before it.
- The release workflow always builds all four targets, and the release script's
  own test pins that every candidate names all four.
