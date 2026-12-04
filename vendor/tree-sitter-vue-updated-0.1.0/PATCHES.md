# Local compatibility patch

Source: `tree-sitter-vue-updated` 0.1.0, crates.io archive SHA-256
`78cced828e25f82c788b240454a9def2a29f58f8f78214c20f51032a2b840dde`, upstream
commit `e2de2f87b5d6431f6e8861e17191df465714b203`.

The Vue grammar ships a copy of the HTML grammar's external scanner and
compiles it into itself: `src/scanner.cc` includes `src/tree_sitter_html/scanner.cc`
for the `Scanner` class and the token names it uses. That copy exports the five
`tree_sitter_html_external_scanner_*` entry points under the HTML grammar's own
names, and the HTML grammar -- which this app also links, because a `.html`
file is read with it -- exports the same five names. Two definitions of one
symbol in one binary mean the link decides which one answers, and the two
scanners do not number their tokens alike: the HTML parser then reads a
grammar the scanner does not produce, and an HTML file is coloured from the
first two lines and nothing after them.

The five entry points in the bundled copy are renamed to
`tree_sitter_vue_bundled_html_external_scanner_*`. Nothing calls them: the Vue
grammar calls its own `tree_sitter_vue_external_scanner_*` entry points, and
the copy is here only because the file is shared. The grammar, the parser, the
queries and the bindings are otherwise unchanged.

The archive also carried the upstream README, its own `Cargo.lock`,
`Cargo.toml.orig` and `.cargo_vcs_info.json`. The README is kept because the
manifest names it; the other three are not read by the build, and the commit
they record is the one written above, so they are not vendored. Everything the
grammar needs to compile is here, and the whole directory is hash-pinned by
`scripts/patched-vue.mjs`.
