//! The three dialects this grammar holds, reached the way this workspace's
//! other vendored grammars reach theirs: through `tree-sitter-language`'s
//! `LanguageFn`.
//!
//! The published crate's binding asks for `tree-sitter ~0.20`, which is a
//! second copy of the parser runtime beside the one the locked graph already
//! holds, so the binding here is written against the `LanguageFn` the current
//! runtime reads. See `PATCHES.md`.

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_csv() -> *const ();
    fn tree_sitter_psv() -> *const ();
    fn tree_sitter_tsv() -> *const ();
}

/// The comma-separated dialect.
pub const LANGUAGE_CSV: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_csv) };
/// The pipe-separated dialect.
pub const LANGUAGE_PSV: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_psv) };
/// The tab-separated dialect.
pub const LANGUAGE_TSV: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_tsv) };

/// The node types the comma-separated dialect declares.
pub const NODE_TYPES_CSV: &str = include_str!("../../csv/src/node-types.json");
/// The node types the pipe-separated dialect declares.
pub const NODE_TYPES_PSV: &str = include_str!("../../psv/src/node-types.json");
/// The node types the tab-separated dialect declares.
pub const NODE_TYPES_TSV: &str = include_str!("../../tsv/src/node-types.json");

/// The upstream highlight query for the comma-separated dialect.
pub const HIGHLIGHTS_QUERY_CSV: &str = include_str!("../../csv/queries/highlights.scm");
/// The upstream highlight query for the pipe-separated dialect.
pub const HIGHLIGHTS_QUERY_PSV: &str = include_str!("../../psv/queries/highlights.scm");
/// The upstream highlight query for the tab-separated dialect.
pub const HIGHLIGHTS_QUERY_TSV: &str = include_str!("../../tsv/queries/highlights.scm");
