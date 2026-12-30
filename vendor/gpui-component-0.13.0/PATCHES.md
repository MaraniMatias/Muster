# Local patches to `gpui-component` 0.13.0

This directory starts from the published `gpui-component` 0.13.0 source
(archive SHA-256 `e2e4f712c3556b092e2865b46ad21f24f991161420ecdba3ca86ad065c3`). The
patches below port the local 0.8.0 diff behavior to the newer API without
changing manifests, dependencies, grammars, or unrelated upstream features.
`scripts/patched-gpui-component.mjs` pins the resulting complete tree.

## Contextual diff syntax

`DiffFile::with_syntax_source` retains an optional complete source per side for
syntax preparation only; patch rows, hunks, line coordinates, and review
positions remain those parsed from the diff. `syntax_spans` parses a supplied
side once, maps captures back by one-based source line, and accepts a mapping
only when its text agrees with the patch row (including CRLF handling). The
existing independent-hunk parser remains the fallback when no full source is
provided, so disconnected patch fragments are never concatenated. Existing
line-length limits still apply.

`SyntaxHighlighter::capture_names` now leaves the injection query enabled and
uses `update`'s existing bounded injection parser, including its range and work
limits. The 0.13 layer reset and capture-cache invalidation remain in place.
Grammar definitions and editor update behavior are unchanged. `DiffState::syntax_highlights_for_test`
is available only with `test-support` to inspect the prepared painter spans.

App integration coverage includes
`diff_injections_use_full_sources_without_moving_review_anchors` and
`diff_full_source_spans_keep_crlf_tabs_and_unicode_coordinates` in
`app/src/inspector_tests.rs`.

## Shared syntax queries

Diff jobs and editors reuse up to four sets of immutable Tree-sitter queries.
A hit requires the same registered grammar and full language configuration.
A different grammar supplied by a parser factory bypasses the cache. Compilation
happens outside its lock. Parsers, document text, trees, captures, theme styles
and injection layers remain local to each highlighter.

## Incremental diff presentation

`DiffState::set_files` retains completed emphasis only for the same parsed
document, language and syntax sources. The viewer uses the existing path
index via `file_ix` to reuse parsed files even after reordering.
Each background job starts near the
current viewport, skipping empty placeholders. Option changes invalidate all
presentations. `pause_presentation` stops hidden work until the next render;
`presentation_bytes` accounts for retained span buffers. Built-in syntax
spans no longer reserve space for an application-supplied highlight style.

See `diff_refresh_preserves_only_matching_syntax_and_starts_at_the_viewport`
in `app/src/inspector_tests.rs` and `perf_diff_syntax_ready` in `app/src/perf.rs`.

## Reader place when files change

`DiffState::set_files` now saves the reader's file path, row identity, source
line when available, and offset within the row before replacing files. It
splices the rows and restores by path and row/source line, preserving the
viewport across file reorderings and patch revisions while keeping the
existing selection reset behavior. `rebuild_at_anchor` uses the same anchor
model. The `scroll_top_position_for_test` and `syntax_highlights_for_test`
helpers are both gated by `test-support`.

The upstream `top_visible_line`, `DiffEvent::Scrolled`, and sticky-pin state
remain unchanged. Upstream 0.13 already measures and tracks the pinned bar via
`record_pinned_bar`, `pinned_file`, and `pinned_slide`, so the separate 0.8
sticky-height bookkeeping was not reintroduced. Reader-place coverage includes
`opening_a_file_does_not_move_the_reader`,
`a_patch_that_reorders_its_files_keeps_the_readers_place`, and
`a_newer_patch_keeps_the_reader_on_the_same_source_line` in
`app/src/app_tests.rs`.

## Pinned-header content slot

Upstream 0.13 already owns sticky-header behavior: `Diff::sticky_header`, the
private `render_pinned_header` element, `pinned_file`, `pinned_slide`, and
`record_pinned_bar`. Its pinned copy is already a separate element with the
namespaced `("diff-pinned-header", file)` identity and is lifted using its own
measured height. That machinery is kept rather than replaced or duplicated.

The port adds the public `Diff::render_pinned_header` content slot. The existing
`file_header_bar` selects it only for the pinned copy and falls back to
`render_header` when unset; the pinned shell, measurement, and wheel handling
remain upstream-owned. The app again supplies both renderers, and its pinned
copy ID naming is unchanged. Existing coverage includes
`the_header_of_the_file_being_read_stays_at_the_top` and
`the_pinned_header_steps_aside_for_the_next_header`.

## Diff annotation hit target

`add_annotation_button` now ends at the source-text boundary rather than
extending a row-height square into the text column. It accounts for the
indicator width and limits the hit target to the available gutter when line
numbers are hidden, preserving the action while allowing a text selection to
start at the first source character. App coverage is in
`diff_code_can_be_selected_and_copied_while_a_note_is_marked` in
`app/src/inspector_tests.rs`.
