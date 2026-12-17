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

use crate::app::MONO_FONT_FAMILY;
use crate::theme::Roles;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, point, px, AnyElement, App, InteractiveElement, IntoElement, KeyDownEvent, Modifiers,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
};
use std::cell::RefCell;
use std::rc::Rc;

/// How many records are built beyond the top, so a scroll by a few rows does
/// not wait for the next frame.
const OVERSCAN_ROWS: usize = 10;
/// The room one cell keeps on either side of its text.
const CELL_PADDING: f32 = 16.;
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

#[derive(Default)]
struct ColumnMetrics {
    font_size: f32,
    widths: Vec<f32>,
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
    (size * crate::terminal::LINE_HEIGHT).ceil() + 4.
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

/// The width a text takes in the face the cells are drawn in.
///
/// The cells are code, so they are measured in the monospace face the terminal
/// and the document use, and not in the interface face the panel's own rows are
/// measured in.
fn mono_width(window: &Window, text: &str, size: f32) -> f32 {
    let style = gpui_kit::TextStyle {
        font_family: MONO_FONT_FAMILY.into(),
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
fn column_widths(
    mode: GridMode,
    columns: &[String],
    rows: &[impl GridRecord],
    window: &Window,
    size: f32,
) -> Vec<f32> {
    let mut measured = Vec::with_capacity(columns.len() + usize::from(mode == GridMode::Diff));
    if mode == GridMode::Diff {
        let status_width = mono_width(window, "Modified", size) + CELL_PADDING;
        measured.push(status_width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH));
    }
    measured.extend(columns.iter().enumerate().map(|(index, name)| {
        let mut widest = mono_width(window, name, size);
        for row in rows.iter().take(MEASURED_ROWS) {
            if widest + CELL_PADDING >= MAX_COLUMN_WIDTH {
                break;
            }
            if let Some(cell) = row.as_row().cells.get(index) {
                widest = widest.max(mono_width(window, cell, size));
            }
        }
        (widest + CELL_PADDING).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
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
    width: f32,
    height: f32,
    background: Option<gpui_kit::Hsla>,
    test_id: Option<SharedString>,
    roles: Roles,
) -> AnyElement {
    let cell = div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .px(px(CELL_PADDING / 2.))
        .flex()
        .items_center()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .font_family(MONO_FONT_FAMILY)
        .text_color(roles.text)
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
        metrics.widths = column_widths(mode, columns, rows, window, metrics.font_size);
        metrics.ends = metrics
            .widths
            .iter()
            .scan(0., |sum, width| {
                *sum += width;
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
    let widths = &metrics.widths[visible.start + usize::from(status)..visible.end];
    let scrolled = -grid.vertical.offset().y;
    let top = (scrolled.as_f32() / height).floor().max(0.) as usize;
    let (drawn, above, below) = row_window(
        rows.len(),
        top,
        height,
        window.viewport_size().height.as_f32(),
    );

    let header_cell = |width| {
        div()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .px(px(CELL_PADDING / 2.))
            .flex()
            .items_center()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .font_family(MONO_FONT_FAMILY)
            .text_color(roles.text)
            .border_r_1()
            .border_color(roles.border)
    };
    let mut header_cells = Vec::with_capacity(visible.len());
    if status {
        header_cells.push(
            header_cell(metrics.widths[0])
                .id(SharedString::from(format!("{id}-change-header")))
                .test_support()
                .aria_label("Change")
                .child("Change")
                .into_any_element(),
        );
    }
    header_cells.extend(columns[first..].iter().zip(widths).map(|(name, width)| {
        header_cell(*width)
            .child(cell_text(name))
            .into_any_element()
    }));
    let header = div()
        .id(SharedString::from(format!("{id}-header")))
        .test_support()
        .flex_none()
        .flex()
        .h(px(height))
        .bg(roles.surface)
        .pl(px(inset))
        .border_b_1()
        .border_color(roles.border)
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
                    metrics.widths[0],
                    height,
                    None,
                    Some(SharedString::from(format!("{id}-change-{index}"))),
                    roles,
                ));
            }
            cells.extend(row.cells.iter().skip(first).zip(widths).enumerate().map(
                |(column, (text, width))| {
                    let changed = row.changed.contains(&(first + column));
                    cell(
                        text,
                        *width,
                        height,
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
        .w(px(total_width))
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

    #[test]
    fn a_wide_table_shapes_only_the_visible_columns_and_neighbors() {
        let metrics = ColumnMetrics {
            widths: vec![80.; 10_000],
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
