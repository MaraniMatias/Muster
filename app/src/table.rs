//! A delimited file drawn as the grid it is.
//!
//! A `.csv` opened as text is a wall of wrapped lines in which no column lines
//! up with the one above it. This module draws the same file as a table: a
//! header row that stays at the top while the records scroll under it, columns
//! measured once from the text they hold, and — in a diff — the cells a change
//! touched marked on the record they belong to.
//!
//! The records are windowed the way the Files tree's are: a fixed number of
//! rows is built either side of the top, and the rest of the table is space
//! above and below them, so the scrollbar belongs to the whole table and a file
//! of twenty thousand records costs the same to draw as one of twenty.

use crate::app::MONO_FONT_FAMILY;
use crate::theme::Roles;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
};
use std::sync::{Arc, OnceLock};

/// How many records are built either side of the one at the top.
const WINDOW_ROWS: usize = 64;
/// How many records are built beyond the top, so a scroll by a few rows does
/// not wait for the next frame.
const OVERSCAN_ROWS: usize = 10;
/// The room one cell keeps on either side of its text.
const CELL_PADDING: f32 = 16.;
/// A column narrower than this reads as a column nobody can tell apart.
const MIN_COLUMN_WIDTH: f32 = 64.;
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
pub(crate) struct GridRow<'a> {
    pub cells: &'a [String],
    pub tone: RowTone,
    /// The columns whose value is not the same on both sides.
    pub changed: &'a [usize],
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
    widths: Arc<OnceLock<Arc<Vec<f32>>>>,
}

impl Grid {
    pub(crate) fn new() -> Self {
        Self {
            vertical: ScrollHandle::new(),
            horizontal: ScrollHandle::new(),
            widths: Arc::new(OnceLock::new()),
        }
    }
}

impl Default for Grid {
    fn default() -> Self {
        Self::new()
    }
}

/// The height one record is drawn at: the face's own line box, the same ratio
/// the terminal grid and the document's rows are drawn at.
fn row_height(cx: &App) -> f32 {
    let size = gpui_kit::component::Theme::global(cx)
        .mono_font_size
        .as_f32();
    (size * crate::terminal::LINE_HEIGHT).ceil()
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
    // A column is never wider than MAX_COLUMN_WIDTH, so a cell far longer than
    // that is measured by its head: shaping a field of a hundred thousand
    // characters to learn that it is wider than the widest a column may be is
    // work the answer cannot use.
    let measured = text
        .char_indices()
        .nth(MAX_MEASURED_CHARS)
        .map_or(text, |(end, _)| &text[..end]);
    let run = style.to_run(measured.len());
    window
        .text_system()
        .shape_line(measured.into(), px(size), &[run], None)
        .width()
        .as_f32()
}

/// The width a column takes, measured once from the header and the first
/// records it holds.
fn column_widths(
    widths: &OnceLock<Arc<Vec<f32>>>,
    mode: GridMode,
    columns: &[String],
    rows: &[GridRow],
    window: &Window,
    cx: &App,
) -> Arc<Vec<f32>> {
    widths
        .get_or_init(|| {
            let size = gpui_kit::component::Theme::global(cx)
                .mono_font_size
                .as_f32();
            let mut measured =
                Vec::with_capacity(columns.len() + usize::from(mode == GridMode::Diff));
            if mode == GridMode::Diff {
                let status_width = mono_width(window, "Modified", size) + CELL_PADDING;
                measured.push(status_width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH));
            }
            measured.extend(columns.iter().enumerate().map(|(index, name)| {
                let mut widest = mono_width(window, name, size);
                for row in rows.iter().take(MEASURED_ROWS) {
                    if let Some(cell) = row.cells.get(index) {
                        widest = widest.max(mono_width(window, cell, size));
                    }
                }
                (widest + CELL_PADDING).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
            }));
            Arc::new(measured)
        })
        .clone()
}

/// The records to build, and the space the rest of the table takes above and
/// below them.
fn row_window(total: usize, top: usize, height: f32) -> (std::ops::Range<usize>, f32, f32) {
    let start = total
        .saturating_sub(WINDOW_ROWS)
        .min(top.saturating_sub(OVERSCAN_ROWS));
    let end = start.saturating_add(WINDOW_ROWS).min(total);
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
    let text = SharedString::from(text.to_owned());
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
    rows: &[GridRow],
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
    let widths = column_widths(&grid.widths, mode, columns, rows, window, cx);
    let data_width_offset = if mode == GridMode::Diff { 1 } else { 0 };
    let total_width = widths.iter().sum::<f32>().max(1.);
    let scrolled = -grid.vertical.offset().y;
    let top = (scrolled.as_f32() / height).floor().max(0.) as usize;
    let (drawn, above, below) = row_window(rows.len(), top, height);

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
            .text_color(roles.text_muted)
            .border_r_1()
            .border_color(roles.border)
    };
    let mut header_cells = Vec::with_capacity(widths.len());
    if mode == GridMode::Diff {
        header_cells.push(
            header_cell(widths[0])
                .id(SharedString::from(format!("{id}-change-header")))
                .test_support()
                .aria_label("Change")
                .child("Change")
                .into_any_element(),
        );
    }
    header_cells.extend(
        columns
            .iter()
            .zip(widths.iter().skip(data_width_offset))
            .map(|(name, width)| {
                header_cell(*width)
                    .child(SharedString::from(name.clone()))
                    .into_any_element()
            }),
    );
    let header = div()
        .id(SharedString::from(format!("{id}-header")))
        .test_support()
        .flex_none()
        .flex()
        .h(px(height))
        .bg(roles.surface)
        .border_b_1()
        .border_color(roles.border)
        .children(header_cells);

    let body = div()
        .id(SharedString::from(format!("{id}-rows")))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_scroll()
        .track_scroll(&grid.vertical)
        .child(div().flex_none().h(px(above)))
        .children(drawn.clone().map(|index| {
            let row = &rows[index];
            let background = match row.tone {
                RowTone::Plain => None,
                RowTone::Added => Some(roles.status.added.opacity(0.12)),
                RowTone::Removed => Some(roles.status.removed.opacity(0.12)),
                RowTone::Modified => None,
            };
            let mut cells = Vec::with_capacity(widths.len());
            if mode == GridMode::Diff {
                let label = match row.tone {
                    RowTone::Plain => "",
                    RowTone::Modified => "Modified",
                    RowTone::Added => "Added",
                    RowTone::Removed => "Removed",
                };
                cells.push(cell(
                    label,
                    widths[0],
                    height,
                    None,
                    Some(SharedString::from(format!("{id}-change-{index}"))),
                    roles,
                ));
            }
            cells.extend(
                row.cells
                    .iter()
                    .zip(widths.iter().skip(data_width_offset))
                    .enumerate()
                    .map(|(column, (text, width))| {
                        let changed = row.changed.contains(&column);
                        cell(
                            text,
                            *width,
                            height,
                            changed.then(|| roles.status.added.opacity(0.22)),
                            None,
                            roles,
                        )
                    }),
            );
            div()
                .id(SharedString::from(format!("{id}-row-{index}")))
                .test_support()
                .flex_none()
                .flex()
                .h(px(height))
                .when_some(background, |row, background| row.bg(background))
                .border_b_1()
                .border_color(roles.border)
                .children(cells)
                .into_any_element()
        }))
        .child(div().flex_none().h(px(below)));

    let mut table = div()
        .id(SharedString::from(format!("{id}-table")))
        .flex_1()
        .min_h_0()
        .w(px(total_width))
        .flex()
        .flex_col()
        .child(header)
        .child(body);
    if let Some(notice) = notice {
        table = table.child(
            div()
                .flex_none()
                .px(px(8.))
                .py(px(4.))
                .text_color(roles.text_muted)
                .child(notice),
        );
    }

    div()
        .id(SharedString::from(id.to_owned()))
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_scroll()
        .track_scroll(&grid.horizontal)
        .child(table)
        .into_any_element()
}
