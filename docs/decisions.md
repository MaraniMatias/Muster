# Muster — decisions and their reasons

Why Muster is the way it is. These are records, not instructions: nothing here
is a rule to follow, and a change of mind is a new decision rather than an
edit to an old one. The rules live in `docs/rules.md`; the behaviour lives in
`docs/product.md`.

## Index

- Not the terminal's palette
- The code's size, and the height of its rows
- Syntax: two tables, and why there are two
- File icons: their own palette, and their own generator
- The app's motion is off
- On Linux, the app fills the window

The first five records are the reasoning behind the **Native UI design system**
in `docs/product.md`; the sixth is the reasoning behind the window on Linux.

### Not the terminal's palette

`crate::terminal::Palette` is a separate contract and is not themed. It is what
a VT sequence asked for: ANSI indices, OSC colours, an explicit background. The
application draws it verbatim, and no role here reaches `TerminalHost::resolve_color`.
There is no terminal preference, no theme preference and no switcher: one
appearance, dark, chosen by `main.rs` before the first window opens.

The terminal grid, editor and diff share one body background:
`highlight_theme.editor.background` is `theme.background`. Keep terminal palette
colors separate from the UI theme; no chrome role reaches
`TerminalHost::resolve_color`.

### The code's size, and the height of its rows

A row holds **every glyph the grid can draw**: the text face's line box, the
box its glyphs are drawn in, from the face's own ascent to its own descent,
and the icon face's ink, which reaches further. The bundled text face's line
box is 2400 of its 1950 units — 1800 up and 600 down — so 1.2308 of the em, and
the bundled icon face's tallest private use glyph reaches 1857 up and 618
down, so 1.2692 of the em. That larger ratio
(`app/src/terminal/view.rs`) is what the document's rows are drawn at too,
rather than the toolkit's 1.5, so a file read beside a terminal is set like the
code it sits next to.

The grid **measures** its row from the face that draws it, rounding the ascent
plus descent up to whole pixels, and holds the icon face's ink as well. The
old 1.2 ratio could make the row shorter than the bundled face's line box. Do
not multiply that measured line box by another spacing ratio: that adds
excessive space and separates stacked block glyphs. The baseline sits below
the tallest ink the row holds, so an icon reaches neither into the row above
nor into the one below, and a block element — which the face draws across its
whole line box — fills all but that overhang of the cell it is in. Fallback
fonts use their own measured line box.

The sizes are preferences, and the panel's number is the number the surface is
drawn at: the grid's is `terminal.fontSize`, and the document's and the diff's
is `editor.fontSize`. They are read when the app starts, so a size that changes
needs a restart. The diff's own rows are the toolkit's — `Diff` computes them
at 1.6 of the size — and the app cannot change that without forking it.

### Syntax: two tables, and why there are two

A grammar's capture is a Legacy meaning spelled its own way. `SYNTAX_TOKENS`
answers the names the toolkit's highlight theme holds a key for;
`CAPTURE_ALIASES` renames the ones it holds **no** key for (`@escape`,
`@namespace`, `@parameter`, `@module`, …) in each registered query at install
time. A capture that reaches neither table is painted in the editor's own ink,
so a new grammar's query is not done when it compiles — it is done when every
name it emits is in one of the two.
`theme::tests::every_capture_a_grammar_can_emit_wears_a_legacy_token` states the
contract from the grammar's side, and
`every_grammar_has_had_its_captures_renamed` fails if the pass missed one.

The toolkit ships no Gherkin grammar, so the one a `.feature` file is read with
is vendored under `vendor/` and registered by `theme::install`, with its query
written there against the node names that grammar declares. Its tree is
hash-pinned by `scripts/patched-gherkin.mjs`, like every other vendored crate
the audit is asked to trust.

**A grammar is one version, and it is the one its query was written for.** The
C# grammar is the app's own: the toolkit's copy of it is not linked, because
two copies of one grammar crate are two copies of the same C symbols in one
binary, and the link keeps one of them -- not the same one on every platform.
A query answers the grammar it was written for and not the other one, so a
file is read with no colours at all where the other copy won. The app
registers the grammar and the query together in `theme::install`, as it does
for Vue, Gitignore, INI, SVG and Gherkin.
`theme::tests::the_locked_graph_holds_one_version_of_every_grammar` fails when
the locked graph holds two versions of one grammar crate.

The toolkit ships no SVG grammar either, and SVG is XML: the pinned upstream XML
grammar reads it and `theme::install` registers it under SVG's own name, so the
picker says SVG and the file is read as one. The query is the XML one, so the
names it emits that this theme holds no key for -- `markup` and its family, and
`error` -- are answered by `CAPTURE_ALIASES`.

**Two grammars that share a symbol name share one scanner.** The Vue grammar
ships a copy of the HTML grammar's scanner and compiles it into itself, and
that copy exported the HTML grammar's own five entry points. The app links
both grammars, so the link decided which scanner the HTML parser got, and the
two scanners do not number their tokens alike: the parser then read a grammar
the scanner does not produce, and an HTML file was coloured from its first two
lines and nothing after them. The bundled copy is vendored with its entry
points renamed -- `vendor/tree-sitter-vue-updated-0.1.0/PATCHES.md`, hash-pinned
by `scripts/patched-vue.mjs` -- and
`document::tests::an_html_file_is_coloured_all_the_way_down` pins the file
that was half-coloured.

### File icons: their own palette, and their own generator

`theme::Ink` is the second contract that is not the app's chrome. A file icon is
a drawing wearing the colours Catppuccin drew it in, the way a VT sequence wears
what it asked for; `Roles::ink` holds the values, and nothing else in the crate
names one.

`app/src/file_icons/data.rs` is generated by
`scripts/generate-native-file-icons.mjs`, which reads the vendored Catppuccin
module rather than a Catppuccin checkout, and carries Catppuccin's MIT notice.
Do not hand-edit it; regenerate. The one thing that cannot be copied is colour:
GPUI rasterizes an SVG to a single-colour alpha mask, so a drawing that paints
with three inks is three layers, each a complete SVG, stacked in one box and
tinted per layer. The generator enforces that every layer carries a paint usvg can
parse, that every shape lands in exactly one layer, and that no rule key carries a
dot — a key with a dot is one no file name can be asked about, which is how Legacy
reaches a third fewer rules than the theme defines.

### The app's motion is off

`main.rs` sets `cx.set_reduce_motion(true)` before the first window opens. The
toolkit's elastic scroll wrapper stretched the diff and the document past their
ends on a fast scroll and kept the wheel while it did, which read as a second
scroll moving the whole panel; the stretch is off everywhere now, and the
symptom was gone. The animations go with it: dialogs, menus and loading
spinners are static.

**The elastic scroll is off on purpose, everywhere.** It was never liked, so
there is no surface where it is worth keeping, and the global switch is the
cheapest way to say so. The price is the animations, and they are the one
thing a narrower switch would bring back: the diff and the editor are
narrowed in the vendored `gpui-component` tree, which moves its hash pin, and
the Markdown reading needs a change in `gpui-base`, which is not vendored and
would have to be. The sidebar, the Files tree and the delimited table scroll
over a plain scroll and never stretched. `docs/scroll-bounce-candidate.md` has
the whole record.

## On Linux, the app fills the window

**The window manager draws the frame.** The app does not ask for client-side
decorations on Linux, so the window manager owns the caption and the window's
controls. Two reasons, and both are the toolkit's client-side decorations
rather than the app's own code: they reserve a twenty-pixel band on every side
for the shadow they draw, and that band is a margin around the app — the
window's own controls sit twenty pixels away from the corner the pointer goes
to, the app is framed rather than filling the window, and the band is gone when
the window is tiled, so the app looks different maximized than it does not; and
the controls they draw do not answer the click, so minimize, maximize and close
are three buttons that do nothing. The band belongs to the decorations and not
to the app's own frame, so setting the app's frame to zero was never enough.

Windows is **not a current target**, and the tree does not compile for it today.
Nothing in `core/src` or `app/src` is conditioned on Windows: `core/src/files.rs`
imports `std::os::fd` and `std::os::unix` unconditionally, and so do
`app/src/document.rs` and `app/src/terminal/session.rs`. The `#[cfg(not(unix))]`
arms that do exist -- in the PTY, in the session's shell lookup, in Git
discovery -- are fallbacks that cannot be reached while those imports are
unconditional; they are not a Windows port and nothing verifies them. If Windows
becomes a target, those imports need the `cfg` and CI needs a job that builds for
it; until then, no statement here should be read as describing Windows
behaviour.

The native directory picker is the desktop portal on Linux, and a portal is a
service the desktop session may not run. **The picker is the first answer and
the typed path is the second**: when the native picker cannot open, the app
asks for the path in a dialog of its own, so that adding a directory is never
a button that does nothing. The `.deb` depends on `xdg-desktop-portal` and
`xdg-desktop-portal-gtk` so that a fresh install has one.
