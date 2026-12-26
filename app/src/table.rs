//! A delimited file drawn as the grid it is.
//!
//! A `.csv` opened as text is a wall of wrapped lines in which no column lines
//! up with the one above it. This module draws the same file as a table: a
//! header row that stays at the top while the records scroll under it, columns
//! measured once from the text they hold, and — in a diff — the cells a change
//! touched marked on the record they belong to.
//!
//! Only a viewport and a small overscan are built. The remaining rows are space
//! above and below them, so the scrollbar belongs to the whole table and a file
//! of twenty thousand records costs the same to draw as one of twenty.

use crate::app::{MONO_FONT_FAMILY, UI_FONT_FAMILY};
use crate::theme::Roles;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, point, px, relative, AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, Modifiers, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt, Window,
};
use std::cell::RefCell;
use std::rc::Rc;

/// How many records are built beyond the top, so a scroll by a few rows does
/// not wait for the next frame.
const OVERSCAN_ROWS: usize = 10;
/// Combined horizontal insets, shared by measurement, headings and values.
const CELL_PADDING: f32 = 24.;
/// A column narrower than this reads as a column nobody can tell apart.
const MIN_COLUMN_WIDTH: f32 = 76.;
/// A column wider than this is a field that holds a paragraph; the cell is cut
/// with an ellipsis and the source view is where the whole of it is read.
const MAX_COLUMN_WIDTH: f32 = 420.;
/// How many records a column is measured from.
///
/// The width of a column is what its widest cell wants, and a file of twenty
/// thousand records is not measured to its last row: the first few hundred say
/// what the column is, and a rare long value further down is cut rather than
/// widening every row above it.
const MEASURED_ROWS: usize = 200;
/// How many characters of one cell are measured before the column is decided.
const MAX_MEASURED_CHARS: usize = 256;

/// How a record stands against the other side of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowTone {
    /// A record both sides hold, unchanged.
    Plain,
    /// A record both sides hold, with cells that differ.
    Modified,
    /// A record only the new side holds.
    Added,
    /// A record only the old side holds.
    Removed,
}

/// Which reading the grid serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GridMode {
    /// A document preview, with no row-change column.
    Preview,
    /// A comparison, with row changes named in text.
    Diff,
}

/// One record of a grid.
#[derive(Clone, Copy)]
pub(crate) struct GridRow<'a> {
    pub cells: &'a [String],
    /// A modified cell's old value also informs alignment.
    previous: Option<&'a [String]>,
    pub tone: RowTone,
    /// The columns whose value is not the same on both sides.
    pub changed: &'a [usize],
}

/// Borrow just the sampled and visible records, without building a second
/// list of every record in a document on each frame.
pub(crate) trait GridRecord {
    fn as_row(&self) -> GridRow<'_>;
}

impl GridRecord for Vec<String> {
    fn as_row(&self) -> GridRow<'_> {
        GridRow {
            cells: self,
            previous: None,
            tone: RowTone::Plain,
            changed: &[],
        }
    }
}

impl GridRecord for muster_core::csv::RowDiff {
    fn as_row(&self) -> GridRow<'_> {
        use muster_core::csv::RowChange;
        GridRow {
            cells: self
                .new
                .as_deref()
                .or(self.old.as_deref())
                .unwrap_or_default(),
            previous: self.old.as_deref(),
            tone: match self.change {
                RowChange::Unchanged => RowTone::Plain,
                RowChange::Modified => RowTone::Modified,
                RowChange::Added => RowTone::Added,
                RowChange::Removed => RowTone::Removed,
            },
            changed: &self.changed_columns,
        }
    }
}

#[derive(Clone, Copy)]
struct Column {
    width: f32,
    numeric: bool,
}

impl Column {
    fn frame(self, total_width: f32) -> Div {
        div()
            .flex_none()
            // Share spare room proportionally. In a scrolled slice the measured
            // minimum wins, so the cached edges and leading spacer stay exact.
            .w(relative(self.width / total_width))
            .min_w(px(self.width))
            .max_w(px(MAX_COLUMN_WIDTH))
            .h_full()
            .px(px(CELL_PADDING / 2.))
            .flex()
            .items_center()
            .when(self.numeric, |cell| cell.justify_end().text_right())
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
    }
}

#[derive(Default)]
struct ColumnMetrics {
    font_size: f32,
    columns: Vec<Column>,
    /// Cumulative right edges. The header and every row reuse one slice.
    ends: Vec<f32>,
}

impl ColumnMetrics {
    fn visible(&self, x: f32, viewport: f32) -> (std::ops::Range<usize>, f32) {
        // Cover a partial column and one spare on each side. Clamp stale
        // offsets after a font or viewport change to the final full page.
        let total = self.ends.last().copied().unwrap_or_default();
        let left = x.clamp(0., (total - viewport).max(0.));
        let start = self
            .ends
            .partition_point(|&edge| edge <= left)
            .saturating_sub(1);
        let end =
            (self.ends.partition_point(|&edge| edge < left + viewport) + 2).min(self.ends.len());
        let inset = if start == 0 { 0. } else { self.ends[start - 1] };
        (start..end, inset)
    }
}

/// The parts of a grid that outlive the frame it was drawn in.
///
/// The scroll offsets are the reader's, and the widths are measured once from
/// the window that draws them: measuring every column of every frame would be
/// the same work repeated for the same answer.
#[derive(Clone)]
pub(crate) struct Grid {
    pub vertical: ScrollHandle,
    pub horizontal: ScrollHandle,
    columns: Rc<RefCell<ColumnMetrics>>,
}

impl Grid {
    pub(crate) fn new() -> Self {
        Self {
            vertical: ScrollHandle::new(),
            horizontal: ScrollHandle::new(),
            columns: Rc::default(),
        }
    }

    /// Only the focused preview owns these keys. Keep the other axis in place
    /// when paging, and overlap pages by one record to retain reading context.
    pub(crate) fn on_key_down(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        if event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let row = px(row_height(cx));
        let page = (self.vertical.bounds().size.height - row).max(row);
        let y = self.vertical.offset().y;
        let max_y = self.vertical.max_offset().y;
        match event.keystroke.key.as_ref() {
            "left" | "right" => {
                let dx = if event.keystroke.key == "left" {
                    px(MIN_COLUMN_WIDTH)
                } else {
                    -px(MIN_COLUMN_WIDTH)
                };
                let x = self.horizontal.offset().x + dx;
                let max_x = self.horizontal.max_offset().x;
                self.horizontal
                    .set_offset(point(x.clamp(-max_x, px(0.)), px(0.)));
            }
            key => {
                let y = match key {
                    "up" => y + row,
                    "down" => y - row,
                    "pageup" => y + page,
                    "pagedown" => y - page,
                    "home" => px(0.),
                    "end" => -max_y,
                    _ => return,
                };
                self.vertical
                    .set_offset(point(px(0.), y.clamp(-max_y, px(0.))));
            }
        }
        cx.stop_propagation();
        window.refresh();
    }
}

impl Default for Grid {
    fn default() -> Self {
        Self::new()
    }
}

/// Keep the line box plus breathing room for the hairline between records.
fn row_height(cx: &App) -> f32 {
    let size = gpui_kit::component::Theme::global(cx)
        .mono_font_size
        .as_f32();
    (size * crate::terminal::LINE_HEIGHT).ceil() + 10.
}

/// A multiline field still occupies one row. Keep the same bounded prefix
/// for measurement and display; Source retains the complete, original text.
fn cell_text(text: &str) -> SharedString {
    let end = text
        .char_indices()
        .take(MAX_MEASURED_CHARS + 1)
        .enumerate()
        .find(|(index, (_, ch))| *index == MAX_MEASURED_CHARS || matches!(ch, '\r' | '\n'));
    match end {
        Some((_, (end, _))) => format!("{}…", &text[..end]).into(),
        None => text.to_owned().into(),
    }
}

/// A display hint, not a conversion. Reject padding, grouping, exponents and
/// ambiguous identifiers rather than normalizing anything the reader sees.
fn plain_number(text: &str) -> bool {
    if text.len() > MAX_MEASURED_CHARS {
        return false;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (unsigned, None),
    };
    digits(whole) && (whole == "0" || !whole.starts_with('0')) && fraction.is_none_or(digits)
}

/// Sampling is enough for width, never for alignment. Check both sides of a
/// comparison, including the old cells not drawn on a modified row.
fn numeric_column(rows: &[impl GridRecord], index: usize, complete: bool) -> bool {
    let numeric = |cells: &[String]| cells.get(index).is_some_and(|value| plain_number(value));
    complete
        && (2..=MEASURED_ROWS).contains(&rows.len())
        && rows.iter().all(|record| {
            let row = record.as_row();
            numeric(row.cells) && row.previous.is_none_or(numeric)
        })
}

fn text_width(window: &Window, text: &str, size: f32, header: bool) -> f32 {
    let (family, weight) = if header {
        (UI_FONT_FAMILY, FontWeight::SEMIBOLD)
    } else {
        (MONO_FONT_FAMILY, FontWeight::NORMAL)
    };
    let style = gpui_kit::TextStyle {
        font_family: family.into(),
        font_weight: weight,
        font_size: px(size).into(),
        ..Default::default()
    };
    let measured = cell_text(text);
    let run = style.to_run(measured.len());
    window
        .text_system()
        .shape_line(measured, px(size), &[run], None)
        .width()
        .as_f32()
}

/// The width a column takes, measured once from the header and the first
/// records it holds.
fn measure_columns(
    mode: GridMode,
    columns: &[String],
    rows: &[impl GridRecord],
    complete: bool,
    window: &Window,
    size: f32,
) -> Vec<Column> {
    let mut measured = Vec::with_capacity(columns.len() + usize::from(mode == GridMode::Diff));
    if mode == GridMode::Diff {
        let widest = text_width(window, "Modified", size, false)
            .max(text_width(window, "Change", size, true));
        measured.push(Column {
            width: (widest + CELL_PADDING).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH),
            numeric: false,
        });
    }
    measured.extend(columns.iter().enumerate().map(|(index, name)| {
        let mut widest = text_width(window, name, size, true);
        for row in rows.iter().take(MEASURED_ROWS) {
            if widest + CELL_PADDING >= MAX_COLUMN_WIDTH {
                break;
            }
            if let Some(cell) = row.as_row().cells.get(index) {
                widest = widest.max(text_width(window, cell, size, false));
            }
        }
        let width = (widest + CELL_PADDING).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        Column {
            width,
            numeric: width < MAX_COLUMN_WIDTH && numeric_column(rows, index, complete),
        }
    }));
    measured
}

/// Cover even the tallest window, including a partial row at either edge.
/// The window height is available before layout, unlike last frame's bounds.
fn row_window(
    total: usize,
    top: usize,
    height: f32,
    viewport: f32,
) -> (std::ops::Range<usize>, f32, f32) {
    let visible = (viewport / height).ceil() as usize + 1;
    let capacity = visible + 2 * OVERSCAN_ROWS;
    let start = total
        .saturating_sub(capacity)
        .min(top.saturating_sub(OVERSCAN_ROWS));
    let end = start.saturating_add(capacity).min(total);
    (
        start..end,
        start as f32 * height,
        total.saturating_sub(end) as f32 * height,
    )
}

/// One cell: its text, cut to the column, on whatever surface its mark asks
/// for.
fn cell(
    text: &str,
    column: Column,
    total_width: f32,
    background: Option<gpui_kit::Hsla>,
    test_id: Option<SharedString>,
    roles: Roles,
) -> AnyElement {
    let cell = column
        .frame(total_width)
        .font_family(MONO_FONT_FAMILY)
        .text_color(roles.content_text)
        .when_some(background, |cell, background| cell.bg(background));
    let text = cell_text(text);
    if let Some(id) = test_id {
        let cell = cell.id(id).test_support();
        if text.is_empty() {
            cell.into_any_element()
        } else {
            cell.aria_label(text.clone()).child(text).into_any_element()
        }
    } else {
        cell.child(text).into_any_element()
    }
}

/// The grid: a header that stays at the top, the records under it, and the
/// whole of it scrolling sideways together.
pub(crate) fn grid_element(
    mode: GridMode,
    grid: &Grid,
    columns: &[String],
    rows: &[impl GridRecord],
    notice: Option<String>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let id = match mode {
        GridMode::Preview => "document-table-grid",
        GridMode::Diff => "diff-table-grid",
    };
    let roles = Roles::of(cx);
    let height = row_height(cx);
    let font_size = gpui_kit::component::Theme::global(cx).mono_font_size;
    let mut metrics = grid.columns.borrow_mut();
    if metrics.font_size != font_size.as_f32() {
        metrics.font_size = font_size.as_f32();
        metrics.columns = measure_columns(
            mode,
            columns,
            rows,
            notice.is_none(),
            window,
            metrics.font_size,
        );
        metrics.ends = metrics
            .columns
            .iter()
            .scan(0., |sum, column| {
                *sum += column.width;
                Some(*sum)
            })
            .collect();
    }
    let total_width = metrics.ends.last().copied().unwrap_or(1.);
    let (visible, inset) = metrics.visible(
        -grid.horizontal.offset().x.as_f32(),
        window.viewport_size().width.as_f32(),
    );
    let status = mode == GridMode::Diff && visible.contains(&0);
    let first = visible
        .start
        .saturating_sub(usize::from(mode == GridMode::Diff));
    let layout = &metrics.columns[visible.start + usize::from(status)..visible.end];
    let scrolled = -grid.vertical.offset().y;
    let top = (scrolled.as_f32() / height).floor().max(0.) as usize;
    let (drawn, above, below) = row_window(
        rows.len(),
        top,
        height,
        window.viewport_size().height.as_f32(),
    );

    let mut header_cells = Vec::with_capacity(visible.len());
    if status {
        header_cells.push(
            metrics.columns[0]
                .frame(total_width)
                .id(SharedString::from(format!("{id}-change-header")))
                .test_support()
                .aria_label("Change")
                .child("Change")
                .into_any_element(),
        );
    }
    header_cells.extend(columns[first..].iter().zip(layout).map(|(name, column)| {
        column
            .frame(total_width)
            .child(cell_text(name))
            .into_any_element()
    }));
    let header = div()
        .id(SharedString::from(format!("{id}-header")))
        .test_support()
        .flex_none()
        .flex()
        .h(px(height))
        .bg(gpui_kit::component::Theme::global(cx).muted)
        .font_family(UI_FONT_FAMILY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(roles.text)
        .pl(px(inset))
        .border_b_1()
        .border_color(roles.border_strong)
        .children(header_cells);

    let body = div()
        .id(SharedString::from(format!("{id}-rows")))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .track_scroll(&grid.vertical)
        .child(div().flex_none().h(px(above)))
        .children(drawn.map(|index| {
            let row = rows[index].as_row();
            let background = match row.tone {
                RowTone::Plain => None,
                RowTone::Added => Some(roles.status.added.opacity(0.12)),
                RowTone::Removed => Some(roles.status.removed.opacity(0.12)),
                RowTone::Modified => None,
            };
            let mut cells = Vec::with_capacity(visible.len());
            if status {
                let label = match row.tone {
                    RowTone::Plain => "",
                    RowTone::Modified => "Modified",
                    RowTone::Added => "Added",
                    RowTone::Removed => "Removed",
                };
                cells.push(cell(
                    label,
                    metrics.columns[0],
                    total_width,
                    None,
                    Some(SharedString::from(format!("{id}-change-{index}"))),
                    roles,
                ));
            }
            cells.extend(row.cells.iter().skip(first).zip(layout).enumerate().map(
                |(offset, (text, column))| {
                    let changed = row.changed.contains(&(first + offset));
                    cell(
                        text,
                        *column,
                        total_width,
                        changed.then(|| roles.status.added.opacity(0.22)),
                        None,
                        roles,
                    )
                },
            ));
            div()
                .id(SharedString::from(format!("{id}-row-{index}")))
                .test_support()
                .flex_none()
                .flex()
                .h(px(height))
                .pl(px(inset))
                .when(mode == GridMode::Preview, |row| {
                    row.hover(|style| style.bg(roles.hover))
                })
                .when_some(background, |row, background| row.bg(background))
                .border_b_1()
                .border_color(roles.border)
                .children(cells)
                .into_any_element()
        }))
        .child(div().flex_none().h(px(below)));

    let table = div()
        .id(SharedString::from(format!("{id}-table")))
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w(px(total_width))
        .text_size(font_size)
        .line_height(px(height))
        .flex()
        .flex_col()
        .child(header)
        .child(body);
    div()
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .id(id)
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_x_scroll()
                .track_scroll(&grid.horizontal)
                .child(table),
        )
        .when_some(notice, |pane, notice| {
            pane.child(
                div()
                    .id("table-notice")
                    .test_support()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .text_sm()
                    .text_color(roles.text_muted)
                    .aria_label(notice.clone())
                    .child(notice),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use muster_core::csv::{self, Delimiter};

    #[test]
    fn only_consistent_numbers_align_across_ragged_records() {
        let table = csv::parse(
            "Case,Code,Count,Elapsed,Total,Grouped,Sparse\n\
             界,\"001\",+2,-0.06,15,\"1,000\",5\n\
             Beta,002,-1,1.00,unknown,\"2,000\"\n",
            Some(Delimiter::Comma),
            csv::MAX_ROWS,
        );
        let aligned: Vec<_> = (0..table.width)
            .filter(|&index| numeric_column(&table.rows, index, !table.truncated))
            .collect();
        assert_eq!(aligned, [2, 3]);
        assert_eq!(cell_text(&table.rows[0][1]).as_ref(), "001");
        assert_eq!(cell_text(&table.rows[0][2]).as_ref(), "+2");
        assert_eq!(cell_text(&table.rows[1][3]).as_ref(), "1.00");
    }

    #[test]
    fn a_sample_cannot_establish_numeric_alignment() {
        let rows = vec![vec![String::from("42")]; MEASURED_ROWS + 1];
        assert!(!numeric_column(&rows[..0], 0, true));
        assert!(!numeric_column(&rows[..1], 0, true));
        assert!(!numeric_column(&rows[..2], 0, false));
        assert!(numeric_column(&rows[..MEASURED_ROWS], 0, true));
        assert!(!numeric_column(&rows, 0, true));
    }

    #[test]
    fn a_comparison_checks_the_replaced_cells_too() {
        let old = csv::parse("Code,Count\n001,0\n20,2\n", None, csv::MAX_DIFF_ROWS);
        let new = csv::parse("Code,Count\n10,1\n20,2\n", None, csv::MAX_DIFF_ROWS);
        let comparison = csv::diff(&old, &new);
        assert_eq!(comparison.rows[0].as_row().cells[0], "10");
        assert!(!numeric_column(&comparison.rows, 0, true));
        assert!(numeric_column(&comparison.rows, 1, true));
    }

    #[test]
    fn uncertain_or_abbreviated_values_are_not_numbers() {
        for value in [
            "", " ", " 1", "1 ", "-01", "00.5", "+", ".2", "3.", "1.2.3", "2,5", "1e3", "NaN",
            "１２", "1\n2", "1\r2",
        ] {
            assert!(!plain_number(value), "{value:?}");
        }
        assert!(!plain_number(&"7".repeat(100_000)));
    }

    #[test]
    fn a_wide_table_shapes_only_the_visible_columns_and_neighbors() {
        let metrics = ColumnMetrics {
            columns: vec![
                Column {
                    width: 80.,
                    numeric: false
                };
                10_000
            ],
            ends: (1..=10_000).map(|n| n as f32 * 80.).collect(),
            font_size: 14.,
        };
        assert_eq!(metrics.visible(0., 320.), (0..5, 0.));
        assert_eq!(metrics.visible(805., 320.), (9..16, 720.));
        assert_eq!(metrics.visible(900_000., 320.), (9_995..10_000, 799_600.));
        assert_eq!(ColumnMetrics::default().visible(0., 320.), (0..0, 0.));
    }

    #[test]
    fn a_tall_viewport_covers_its_last_row_without_building_the_whole_table() {
        let (range, above, below) = row_window(20_000, 100, 16., 2048.);
        assert!(range.contains(&228));
        assert_eq!(range.len(), 129 + 2 * OVERSCAN_ROWS);
        assert_eq!(above + range.len() as f32 * 16. + below, 20_000. * 16.);
    }

    #[test]
    fn a_long_quoted_field_has_one_bounded_line_and_keeps_its_source() {
        let source = "界".repeat(100_000);
        assert_eq!(
            cell_text(&source).as_ref(),
            format!("{}…", "界".repeat(MAX_MEASURED_CHARS))
        );
        assert_eq!(cell_text("001\r\n002").as_ref(), "001…");
        assert_eq!(cell_text("001").as_ref(), "001");
        assert_eq!(source.len(), 300_000);
    }
}
