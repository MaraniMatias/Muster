# Vendored copy

Source: `amaanq/tree-sitter-csv`, the published crates.io release `1.2.0`,
crate archive SHA-256 recorded in `scripts/patched-csv.mjs`.

The parsers are upstream's, unchanged: `csv/src/parser.c`, `psv/src/parser.c`
and `tsv/src/parser.c` are what the upstream repository's own
`tree-sitter generate` wrote, and the grammars they were generated from are
vendored beside them as `grammar.js` with the `common/define-grammar.js` they
share. The upstream `LICENSE` is here too.

## Why the binding is rewritten

The published crate's `bindings/rust/lib.rs` reaches its parsers through
`tree_sitter::Language`, and its manifest asks for `tree-sitter ~0.20.10`. The
locked graph holds one `tree-sitter`, `0.26`, and a second copy of the parser
runtime would be two copies of the same C symbols in one binary — the problem
the vendored Vue grammar was renamed to avoid. The binding here is written
against `tree-sitter-language`'s `LanguageFn`, the way this workspace's other
vendored grammar does, and the manifest asks for that crate instead of the
runtime. Nothing else changed: the same three entry points, the same node
types, the same upstream queries.

The three dialects are compiled by one build script, each parser with its own
`tree_sitter/parser.h` from beside itself.

## What is not vendored

The upstream tree's Node, Python, Go and Swift bindings, its npm manifest and
its README are not here: none of them is read by this build.

The whole directory is hash-pinned by `scripts/patched-csv.mjs`, which the
RustSec audit asks before it trusts the path dependency.
