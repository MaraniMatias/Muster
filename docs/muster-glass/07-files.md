# 07 · Files, documents, Markdown and tables

[Guide](README.md) · [Reader reference](images/07-markdown.jpg) · [Table reference](images/08-table.jpg)

## Inspector placement and file discovery

**Keep:** [the inspector](../../app/src/inspector.rs) exposes Files and Changes in the same panel. Both dock positions retain the move and close controls. Both respect the same checkout identity. Do not add a second Files tree or a second independent selection when docking.

**Target:** make `Find files…` discoverable near the Files header. At full width use a labeled search button, at narrow widths a named magnifier. The field-like treatment in the mock is illustrative: opening the existing search dialog is the first scope. Do not display an editable inline caret unless genuine inline filtering is separately designed. The existing Commands entry stays.

1. Consult `PaletteAction::FindFiles` availability from [commands](../../app/src/command_palette.rs), including opening, closing, archived, removing and missing-checkout exclusions. Do not enable a route just because the tree is visible. Use the same eligibility and source validation for keyboard and pointer.
2. Enter [the existing picker](../../app/src/command_palette/files.rs). It captures repository, checkout, canonical path and nested roots. Keep the current bounded catalog, filtering semantics, exclusions, limited-results feedback, selected query and loading state. A user opening a search should not initiate one scan per keypress.
3. Preserve distinct messages for scanning, searching, no searchable files, blank input, no match, failed scan and changed work directory. A scan failure leaves Files usable. A changed checkout prompts reopening; an old result must not open the same relative path under a new root.
4. On confirmation, validate the current dialog, source and result identity. Use the existing guarded document-opening flow. Escape returns focus to the originating control when it survives; do not reset tree expansion or scroll.

### Tree rows and large folders

Keep the existing fixed-height window of rows, `ScrollHandle::offset()`, nonshrinking children and spacer arithmetic. A smaller visible glyph does not change scroll stride. Opening one folder preserves other expansions. Collapsing it forgets its listings, pending requests and failures but not similarly prefixed siblings. A late response cannot reopen the folder. Sticky parents follow `treeStickyScroll`. Test folder names wider than the panel, ignored files, duplicate basenames, non-ASCII paths and an unavailable checkout. Keep the current icon generator and palette. Git markers must use existing trustworthy state and remain distinguishable without color.

## One document, several readings

[Document owner](../../app/src/document.rs) · [File boundary](../../core/src/files.rs) · [Current contract](../product.md)

| Resource | Initial/read mode | Source or alternate mode | Required behavior |
| --- | --- | --- | --- |
| Markdown | Rendered reading | Source editor | Preserve links, text selection, current preview commands and guarded edits. |
| SVG | Drawing | Source editor | Keyboard belongs to the visible region, never a hidden caret. |
| CSV, TSV, PSV | Table | Source editor | One parsed reading from the loaded text. Rebuild after a successful save. |
| Code or text | Existing editor | Current grammar and document tools | Keep path copy, grammar choice, indentation and existing save actions. |
| Other formats, failed or oversized reads | Existing preview, refusal or fallback | Only supported operations | Do not reinterpret unsupported data as editable text for visual uniformity. |
| Diff of a delimited file | Patch by default | Existing table comparison | Parse the two compared sides, not another read from disk. |

Use a compact header with path, existing mode controls and applicable actions. Keep Copy path, Close, editing controls and dirty state even if absent from the mock. The visible file remains one window-local pin, not a new persisted tab list. Never move keyboard focus into a hidden editor.

- Dirty means the buffer differs from the loaded text. Undo to the baseline clears dirty. Keep the user in source when a rendered reading would be stale.
- Reuse `request_document_transition` for navigation away. Test Save, Discard, Cancel and failure with the switcher, file picker, terminal, pending review item and close action.
- Preserve the existing write boundary: loaded baseline and target identity checks, read-only refusal, last pre-rename validation and directory sync. Do not promise atomic compare-and-swap against an uncooperative writer. A sync failure after publication means bytes may already be visible. Retain the draft/intent and updated baseline and offer retry rather than navigating or overwriting an external change.
- Avoid fetching new files or following links merely to render a mode switch. Do not add new path or URL handling permissions. Preserve any existing preview focus, error and recovery rules.

## Tabular data

[Table renderer](../../app/src/table.rs) · [Parser and limits](../../core/src/csv.rs)

Keep quote handling, doubled quotes, embedded newlines, extension-specific delimiters and CSV detection in core. Keep `MAX_ROWS` (20,000) and `MAX_DIFF_ROWS` (5,000) with their existing semantics. Count or label a partial reading accurately; never imply all records were rendered or compared. Keep windowed rows, fixed header, sampled widths and synchronized horizontal alignment. Resize and font changes must invalidate the right geometry without reading the file again.

The proposed visual refinement aligns numeric columns consistently only if classification is reliable and bounded. Preserve raw strings including leading zeros, quoted identifiers, signs, decimal separators and blank cells. Never rewrite source from display text. Mixed or uncertain columns stay neutral and left aligned. No new sorting, spreadsheet editing, delimiter rewriting or inferred schema. Test very wide cells, variable field counts, empty files, bounded comparisons and keyboard scrolling with a pinned header.

See [A07 and A12](11-validation.md). Loading and empty views remain opaque and occupy the same body as success.
