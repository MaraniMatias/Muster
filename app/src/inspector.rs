//! Lazy checkout Files and Git Changes inspector.
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, point, px, AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt,
};
use muster_core::navigation::{PanelLayout, StatusDiff};
use muster_core::workspace::{Checkout, Repo, RepoKind};

use crate::{
    app::{
        measured_width, ButtonA11y, InspectorTab, TerminalWindow, ViewKind, ViewOpen, ViewPin,
        WidthCache,
    },
    command_palette::PaletteAction,
    document::{raster_image_from_bytes, DocumentPreview},
    file_icons,
    theme::{
        compact::{
            CONTROL_HEIGHT, CONTROL_RADIUS, HEADER_HEIGHT, ICON, INSET, ROW_HEIGHT, ROW_TEXT_PX,
        },
        Roles,
    },
    tooltip::RestingTooltip,
};

const TREE_STEP: f32 = 14.;
const FOLD_SLOT: f32 = 16.;
const TREE_GAP: f32 = 7.;
const COMPACT_TREE_GAP: f32 = 3.;
const COUNT_GAP: f32 = 4.;
const COUNT_SIZE: f32 = 11.;

fn tree_inset(depth: usize) -> f32 {
    INSET + depth as f32 * TREE_STEP
}

/// The size a Git status letter is drawn at, which is its own column's size.
const STATUS_TEXT_PX: f32 = 10.;

fn read_document(repo: &Repo, checkout: &Checkout, path: &str) -> Result<DocumentPreview, String> {
    match muster_core::files::read_preview(repo, checkout, path) {
        Ok(preview) => {
            if let Some(image) = raster_image_from_bytes(path, preview.text.as_bytes().to_vec()) {
                return Ok(DocumentPreview::Image {
                    path: preview.path,
                    image,
                });
            }
            Ok(DocumentPreview::Text(preview))
        }
        Err(preview_error) => match muster_core::files::read_resource(repo, checkout, path) {
            Ok(bytes) => raster_image_from_bytes(path, bytes)
                .map(|image| DocumentPreview::Image {
                    path: path.to_owned(),
                    image,
                })
                .ok_or(preview_error),
            Err(_) => Err(preview_error),
        },
    }
}

/// The letter a Git status answers with, out of both porcelain columns.
///
/// Map porcelain status to the deliberately limited marker shown in the file tree.
pub(crate) fn file_marker(status: &str) -> &'static str {
    match status {
        "UU" | "AA" | "DD" | "DU" | "UD" | "AU" | "UA" => "U",
        _ if status.contains('A') => "A",
        _ if status.contains('D') => "D",
        _ if status.contains('M') => "M",
        _ => "",
    }
}

/// The row surface, with selection retained while the pointer is over it.
///
/// Hover refines after the rest style, so one closure has to answer both states
/// instead of replacing the selected surface with the plain hover surface.
fn row_chrome(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    roles: Roles,
    selected: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    // Every row is a fixed height, and a flex column will otherwise shrink them to
    // fit: the tree then scrolls by less than it claims and the last rows are
    // unreachable. The height has to be the row's own.
    let row = row.flex_none();
    row.hover(|style| style.bg(roles.row_hover(selected)).text_color(roles.text))
        .when(selected, |row| {
            row.bg(roles.row_rest(true)).text_color(roles.text)
        })
}

/// How wide one tree row wants to be, from its indent to the far end of its columns.
///
/// The file tree is Legacy's `max-content`: the tree scrolls sideways, so a long
/// name is readable rather than shortened to fit. This is that width: the gutter,
/// the fold slot, the icon, the name, and whatever Git printed after it. The
/// control is laid over the row and takes none of this, which is why it is not
/// here. The change set is the other rule and does not come through here: its rows
/// are the panel's width and shorten their names instead.
fn row_width(
    widths: &mut WidthCache,
    window: &gpui_kit::Window,
    depth: usize,
    name: &str,
    status: &FileStatus,
    gap: f32,
) -> f32 {
    let mut width = tree_inset(depth) + FOLD_SLOT + ICON + 2. * gap;
    width += measured_width(widths, window, name, ROW_TEXT_PX);
    if !status.marker.is_empty() {
        width += gap + measured_width(widths, window, status.marker, STATUS_TEXT_PX);
    }
    let mut spacing = gap;
    for label in [status.additions.as_ref(), status.deletions.as_ref()]
        .into_iter()
        .flatten()
    {
        width += spacing + measured_width(widths, window, label, COUNT_SIZE);
        spacing = COUNT_GAP;
    }
    width + INSET
}

/// A folder's state, drawn as a row of the tree.
///
/// It carries the row's chrome and nothing else: no icon, no fold, no Git marker,
/// because none of those belong to a directory that has not answered yet. The retry
/// is the one control a note has, and it asks for the listing again rather than the
/// read, because a directory is what is on screen.
fn note_row(
    path: &str,
    message: &str,
    depth: usize,
    width: gpui_kit::Pixels,
    owner: Rc<(Repo, Checkout)>,
    weak: gpui_kit::WeakEntity<TerminalWindow>,
    roles: Roles,
) -> AnyElement {
    let retry_path = path.to_owned();
    row_chrome(
        div()
            .id(format!("file-note-{path}"))
            .flex()
            .items_center()
            .min_w(width)
            .gap(px(TREE_GAP))
            .h(px(ROW_HEIGHT))
            .pl(px(tree_inset(depth)))
            .pr(px(INSET))
            .child(
                div()
                    .id(format!("file-note-{path}-text"))
                    .test_support()
                    .flex_1()
                    .whitespace_nowrap()
                    .text_color(roles.text_muted)
                    .child(message.to_owned()),
            )
            .child(
                Button::new(format!("retry-list-{path}"))
                    .ghost()
                    .small()
                    .compact()
                    .label("Retry")
                    .accessibility_label(format!("Retry listing {path}"))
                    .on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            app.request_directory(
                                owner.0.clone(),
                                owner.1.clone(),
                                retry_path.clone(),
                                window,
                                cx,
                            );
                            cx.notify();
                        });
                    }),
            ),
        roles,
        false,
    )
    .into_any_element()
}

/// A toolkit button laid over the row with none of its own chrome. It carries
/// the focus ring, accessible name, tooltip and key without masking row states.
fn row_control(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    tooltip: Option<String>,
    selected: bool,
    expanded: Option<bool>,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    Button::new(id)
        .text()
        .cursor_default()
        .absolute()
        .inset_0()
        .p_0()
        .aria_selected(selected)
        .when_some(expanded, |button, expanded| button.aria_expanded(expanded))
        .accessibility_label(label)
        .when_some(tooltip, |button, tooltip| button.resting_tooltip(tooltip))
        .on_click(on_click)
        .into_any_element()
}

/// Bind to the checkout that drew the row, not whichever one is active
/// when the menu command eventually runs. Copying a name needs no disk IO.
pub(crate) fn path_menu(
    checkout: &str,
    path: &str,
    available: bool,
    view: &gpui_kit::WeakEntity<TerminalWindow>,
) -> impl Fn(PopupMenu, &mut gpui_kit::Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
    let checkout = checkout.to_owned();
    let path = path.to_owned();
    let view = view.clone();
    move |mut menu, _, _| {
        for (label, absolute) in [("Copy relative path", false), ("Copy absolute path", true)] {
            let (view, id, path) = (view.clone(), checkout.clone(), path.clone());
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                let _ = view.update(cx, |app, cx| {
                    if app.navigation.active_checkout.as_ref() != Some(&id) {
                        return;
                    }
                    let value = if absolute {
                        let Some(value) = app.document_copy_path(&id, &path) else {
                            return;
                        };
                        value
                    } else {
                        path.clone()
                    };
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(value));
                    app.push_info("Path copied to clipboard", cx);
                });
            }));
        }
        let (view, id, path) = (view.clone(), checkout.clone(), path.clone());
        menu.separator().item(
            PopupMenuItem::new("Open externally")
                .icon(IconName::SquareArrowOutUpRight)
                .disabled(!available)
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |app, cx| {
                        if available
                            && app.navigation.active_checkout.as_ref() == Some(&id)
                            && !app.navigation.archived.contains(&id)
                            && let Some((repo, checkout)) = app.document_source(&id)
                            && !checkout.is_missing
                        {
                            app.open_externally(repo, checkout, path.clone(), window, cx);
                        }
                    });
                }),
        )
    }
}

/// The fold of a stacked folder: a transparent control over the same 16px slot
/// the tree draws a folder's fold in, so the glyph is the tree's own and the
/// click is the fold's.
///
/// The click is stopped on its way out, because the stacked row answers it
/// too: the fold closes the folder and the row brings it into view, and one
/// gesture cannot be both.
fn fold_control(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    left: gpui_kit::Pixels,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    Button::new(id)
        .text()
        .cursor_default()
        .absolute()
        .left(left)
        .top(px((ROW_HEIGHT - FOLD_SLOT) / 2.))
        .size(px(FOLD_SLOT))
        .p_0()
        .aria_expanded(true)
        .accessibility_label(label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .into_any_element()
}

pub(crate) fn panel_header(roles: Roles, row: gpui_kit::Div) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .border_b_1()
        .border_color(roles.border)
        .child(row)
}

pub(crate) fn panel_header_row(tabs: gpui_kit::Div) -> gpui_kit::Div {
    div()
        .flex()
        .flex_none()
        .h(px(HEADER_HEIGHT))
        .items_center()
        .px(px(6.))
        .gap(px(2.))
        .child(tabs)
}

pub(crate) fn panel_action(id: &'static str) -> Button {
    Button::new(id).ghost().xsmall().compact()
}

pub(crate) fn panel_tabs(roles: Roles) -> gpui_kit::Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .p(px(2.))
        .rounded(px(CONTROL_RADIUS + 2.))
        .bg(roles.surface_base.opacity(0.65))
}

/// A static label and optional count over one toolkit button's hit area.
/// The filled selection does not depend on hover or keyboard focus.
pub(crate) fn inspector_tab(
    id: &'static str,
    label: &'static str,
    count: Option<usize>,
    selected: bool,
    roles: Roles,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    div()
        .group(id)
        .relative()
        .flex_1()
        .min_w(px(if count.is_some() { 78. } else { 40. }))
        .h(px(CONTROL_HEIGHT))
        .child(
            div()
                .id(format!("{id}-label"))
                .test_support()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(3.))
                .rounded(px(CONTROL_RADIUS))
                .text_size(px(11.))
                .text_color(roles.text_muted)
                .when(selected, |tab| {
                    tab.bg(roles.selected)
                        .text_color(roles.text)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                })
                .when(!selected, |tab| {
                    tab.group_hover(id, |style| style.bg(roles.hover).text_color(roles.text))
                })
                .group_active(id, |style| style.bg(roles.pressed).text_color(roles.text))
                .child(label)
                .when_some(count, |tab, count| {
                    tab.child(
                        div()
                            .id(format!("{id}-count"))
                            .test_support()
                            .text_size(px(10.))
                            .child(if count > 999 {
                                "999+".to_owned()
                            } else {
                                count.to_string()
                            }),
                    )
                }),
        )
        .child(row_control(
            id,
            label.to_owned(),
            count.map(|count| format!("{label}: {count}")),
            selected,
            None,
            on_click,
        ))
        .into_any_element()
}

/// The ink a Git status letter wears, in Legacy's four rules: primary ink for a
/// modified file, its success and danger inks for the two states a change
/// creates, and the secondary ink for a conflict and for everything else.
fn status_ink(marker: &str, roles: &Roles) -> gpui_kit::Hsla {
    match marker {
        "A" => roles.status.success,
        "D" => roles.status.danger_text,
        "M" => roles.text,
        _ => roles.text_muted,
    }
}

/// Show the status Changes received from Git, rather than collapsing uncommon codes.
pub(crate) fn change_marker(status: &str) -> String {
    status.trim().to_owned()
}

/// The status letter a row carries, in Legacy's column, ink and size.
///
/// The key names the row: an element id is a window-wide identity, so a letter
/// alone would put the same id on every modified row in the list.
pub(crate) fn status_chip(key: &str, marker: &str, roles: Roles) -> impl IntoElement + use<> {
    div()
        .id(format!("row-{key}-status"))
        .test_support()
        .flex_shrink_0()
        .text_size(px(STATUS_TEXT_PX))
        .text_color(status_ink(marker, &roles))
        .child(marker.to_owned())
}

/// Signed counts use the same secondary size as Changes.
fn count_chips(key: &str, status: &FileStatus, roles: Roles) -> impl IntoElement + use<> {
    let count = |kind: &str, text: gpui_kit::SharedString, ink: gpui_kit::Hsla| {
        div()
            .id(format!("row-{key}-{kind}"))
            .test_support()
            .flex_shrink_0()
            .text_size(px(COUNT_SIZE))
            .text_color(ink)
            .child(text)
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(COUNT_GAP))
        .when_some(status.additions.clone(), |tail, text| {
            tail.child(count("add", text, roles.status.success))
        })
        .when_some(status.deletions.clone(), |tail, text| {
            tail.child(count("del", text, roles.status.danger_text))
        })
}

enum ChangeRow {
    Directory(usize),
    File {
        index: usize,
        context: Option<usize>,
    },
}

fn change_path(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("/", path))
}

// Keep Git's order. A short stack shows the directory inside every row.
// With headings, duplicate names need only the part after the common prefix.
fn change_rows(files: &[muster_core::navigation::ChangedFile], inline: bool) -> Vec<ChangeRow> {
    if inline {
        return (0..files.len())
            .map(|index| ChangeRow::File {
                index,
                context: Some(0),
            })
            .collect();
    }
    let mut names = HashMap::<&str, (&str, bool)>::with_capacity(files.len());
    for file in files {
        let (directory, name) = change_path(&file.path);
        names
            .entry(name)
            .and_modify(|(prefix, duplicate)| {
                let shared = prefix
                    .split_inclusive('/')
                    .zip(directory.split_inclusive('/'))
                    .take_while(|(a, b)| a == b && a.ends_with('/'))
                    .map(|(part, _)| part.len())
                    .sum::<usize>();
                *prefix = &prefix[..shared];
                *duplicate = true;
            })
            .or_insert((directory, false));
    }
    let mut rows = Vec::with_capacity(files.len());
    let mut parent = None;
    for (index, file) in files.iter().enumerate() {
        let (directory, name) = change_path(&file.path);
        if parent != Some(directory) {
            rows.push(ChangeRow::Directory(index));
            parent = Some(directory);
        }
        let (prefix, duplicate) = names[name];
        rows.push(ChangeRow::File {
            index,
            context: duplicate.then_some(prefix.len()),
        });
    }
    rows
}

fn change_label(file: &muster_core::navigation::ChangedFile) -> String {
    use std::fmt::Write;

    let mut label = match &file.old_path {
        Some(old) => format!("{old} → {}", file.path),
        None => file.path.clone(),
    };
    if let Some(added) = file.additions {
        let _ = write!(label, "  +{added}");
    }
    if let Some(removed) = file.deletions {
        let _ = write!(label, "  −{removed}");
    }
    label
}

fn change_file_row(
    file: &muster_core::navigation::ChangedFile,
    context: Option<usize>,
    checkout: &str,
    selected: bool,
    view: &gpui_kit::WeakEntity<TerminalWindow>,
    roles: Roles,
) -> AnyElement {
    let path = file.path.clone();
    let menu = path_menu(checkout, &path, crate::diff::on_disk(&file.status), view);
    let (directory, name) = change_path(&path);
    let label = change_label(file);
    let id = checkout.to_owned();
    let weak = view.clone();
    // Each sign keeps its own slot even with two u64-sized totals. The
    // tooltip and accessible name always carry the unabridged values.
    let per_sign = if file.additions.is_some() && file.deletions.is_some() {
        0.23
    } else {
        0.36
    };
    let count = |kind: &str, text: String, ink: gpui_kit::Hsla| {
        div()
            .id(format!("row-{path}-{kind}"))
            .test_support()
            .flex_none()
            .min_w_0()
            .max_w(gpui_kit::relative(per_sign))
            .truncate()
            .text_size(px(ROW_TEXT_PX))
            .text_color(ink)
            .child(text)
    };
    row_chrome(
        div()
            .id(format!("change-{path}"))
            .group(format!("change-row-{path}"))
            .flex()
            .items_center()
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .gap(px(TREE_GAP))
            .pl(px(4.))
            .pr(px(INSET))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(4.))
                    .child(file_icons::element(
                        format!("change-icon-{path}"),
                        name,
                        false,
                        px(ICON),
                        &roles,
                    ))
                    .child(status_chip(&path, &change_marker(&file.status), roles)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .id(format!("change-name-{path}"))
                            .test_support()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ROW_TEXT_PX))
                            .text_color(roles.text)
                            .child(name.to_owned()),
                    )
                    .when_some(
                        context.and_then(|start| directory.get(start..)),
                        |row, hint| {
                            row.child(
                                div()
                                    .id(format!("change-context-{path}"))
                                    .test_support()
                                    .flex_none()
                                    .min_w_0()
                                    .max_w(gpui_kit::relative(0.4))
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(roles.text_muted)
                                    .child(hint.to_owned()),
                            )
                        },
                    ),
            )
            .when_some(file.additions.filter(|n| *n > 0), |row, n| {
                row.child(count("add", format!("+{n}"), roles.status.success))
            })
            .when_some(file.deletions.filter(|n| *n > 0), |row, n| {
                row.child(count("del", format!("−{n}"), roles.status.danger_text))
            })
            .child(row_control(
                format!("change-control-{path}"),
                label.clone(),
                Some(label),
                selected,
                None,
                move |event, window, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        // The status may have refreshed since this row was painted.
                        if app.navigation.active_checkout.as_ref() == Some(&id)
                            && app.files_panel.git_status.get(&id).is_some_and(|status| {
                                status.files.iter().any(|file| file.path == path)
                            })
                        {
                            app.request_diff_destination(
                                &id,
                                Some(path.clone()),
                                None,
                                ViewOpen::from_click(event),
                                window,
                                cx,
                            );
                        }
                    });
                },
            )),
        roles,
        selected,
    )
    .context_menu(menu)
    .into_any_element()
}

/// A folder open above a row, and how deep in the tree it sits.
///
/// Every row carries its own chain rather than the stack being worked out when the tree
/// is scrolled. Legacy scans the rows above the viewport on every scroll event, which
/// costs one pass over the tree, and a tree of ten thousand is exactly the tree where
/// the stack matters. Carrying it makes the same rule an index lookup.
#[derive(Clone)]
pub(crate) struct Ancestor {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) depth: usize,
    /// Where the folder's own row is, so bringing it back into view is one lookup.
    pub(crate) index: usize,
}

/// One line of the tree.
///
/// An entry carries its own icon, its Git markers and its controls. A note stands in
/// for a directory that is still answering, and is a row of the same height, which is
/// why it lives in the list: a note drawn outside the list takes its height from the
/// box above it and moves every row under it every time a folder is opened.
///
/// A row borrows the listing it came from rather than owning a copy of it. The whole
/// tree is walked on every render and sixty-odd rows are drawn from it, so a tree that
/// owned its rows was copying every name in the checkout to show the ones on screen.
pub(crate) enum TreeRow<'a> {
    Entry {
        entry: &'a muster_core::files::FileEntry,
        depth: usize,
        /// The folders open at and above this row, itself included when it is one.
        ancestors: Rc<[Ancestor]>,
    },
    Note {
        /// The directory the note is about, which is also what a retry reads.
        path: &'a str,
        message: &'a str,
        depth: usize,
        /// The folders open above it, which is its parent's chain: a note stands where
        /// its folder's children would be, so it does not interrupt the chain.
        ancestors: Rc<[Ancestor]>,
    },
}

/// What Git did to one path, as the file tree draws it.
///
/// The letter is already [`file_marker`]'s answer: turning a porcelain code into a
/// letter is a drawing decision, and it is made once for an answer rather than once
/// for every row of every render.
#[derive(Clone, Default)]
pub(crate) struct FileStatus {
    /// Empty for a path Git said nothing about, which is a row with no marker.
    pub(crate) marker: &'static str,
    // Prepare once per status response. The width pass and the visible row
    // must use exactly the same labels, including the typographic minus.
    additions: Option<gpui_kit::SharedString>,
    deletions: Option<gpui_kit::SharedString>,
}

/// One checkout's changed files, by path.
///
/// An index rather than a second copy of the status: a row reads its own answer in
/// one hash lookup, and the window builds this once per answer instead of once per
/// render.
pub(crate) type StatusIndex = HashMap<String, FileStatus>;

/// Every changed path of a status, with the letter each one wears.
pub(crate) fn status_index(status: &muster_core::navigation::GitStatus) -> StatusIndex {
    status
        .files
        .iter()
        .map(|file| {
            (
                file.path.clone(),
                FileStatus {
                    marker: file_marker(&file.status),
                    additions: file
                        .additions
                        .filter(|&n| n > 0)
                        .map(|n| format!("+{n}").into()),
                    deletions: file
                        .deletions
                        .filter(|&n| n > 0)
                        .map(|n| format!("−{n}").into()),
                },
            )
        })
        .collect()
}

/// Paths absent from the index and non-file tree rows need no labels.
const NO_CHANGE: FileStatus = FileStatus {
    marker: "",
    additions: None,
    deletions: None,
};

fn status_of<'a>(index: Option<&'a StatusIndex>, path: &str) -> &'a FileStatus {
    index
        .and_then(|index| index.get(path))
        .unwrap_or(&NO_CHANGE)
}

/// The folders open above the first row on screen, oldest first.
///
/// This is Legacy's rule with its arithmetic intact. The stack is drawn over the rows it
/// names, so those rows are hidden, and the folders *they* sit under are what belongs in
/// the stack: repeating until the row stops moving is the fixed point Legacy's own tests
/// pin against a reference that rescans the whole tree on every scroll.
///
/// Empty at the very top of the tree, which the arithmetic alone would not give: the row
/// on screen is then the folder itself, drawn where it is, and it has nothing to say about
/// what is above it. Legacy's test that pins this passes for the wrong reason — it runs
/// in a DOM whose `clientHeight` is zero, so `maxStack` is zero there — and the rule it
/// is pinning is the one written above.
///
/// Each pass measures what the stack hides from the row *on screen*, which never moves,
/// and not from the row the last pass reached: Legacy's `nextTop` is the scroll offset
/// plus the height of the stack, and the scroll offset is the one the tree was scrolled
/// to. Accumulating instead walks down the tree until it runs out of rows and answers
/// with whatever chain the last row it reached carries — nothing at all for a tree whose
/// last row is a file at its root, which is what most trees end with.
pub(crate) fn sticky_ancestors(rows: &[TreeRow<'_>], top: usize, stack: usize) -> Vec<Ancestor> {
    let screen = top.min(rows.len());
    if screen == 0 {
        return Vec::new();
    }
    let ancestors = |at: usize| -> Vec<Ancestor> {
        at.checked_sub(1)
            .and_then(|row| rows.get(row))
            .map(|row| match row {
                TreeRow::Entry { ancestors, .. } | TreeRow::Note { ancestors, .. } => {
                    ancestors.to_vec()
                }
            })
            .unwrap_or_default()
    };
    let mut at = screen;
    let mut held = ancestors(at);
    for _ in 0..=stack {
        let hidden = stack.min(held.len()) + 1;
        let next = screen + hidden;
        if next <= at || next > rows.len() {
            break;
        }
        at = next;
        held = ancestors(at);
    }
    // Trimmed to what the panel holds, keeping the folders nearest the row on screen.
    held.split_off(held.len().saturating_sub(stack))
}

/// How many rows are built either side of the tree's top, and how far the ones that
/// were not built sit from it.
///
/// Legacy names these `TREE_WINDOW_SIZE` and `TREE_OVERSCAN`. The rows that were not
/// built are still there as space above and below, so the scrollbar is the whole tree's
/// and not the window's — which is the part that matters to somebody dragging it.
const WINDOW_ROWS: usize = 64;
const OVERSCAN_ROWS: usize = 10;

fn tree_top_row(scroll: &gpui_kit::ScrollHandle) -> usize {
    (-scroll.offset().y.as_f32() / ROW_HEIGHT).floor() as usize
}

/// The rows to build, and the space the rest of the tree takes above and below them.
pub(crate) fn tree_window(
    total: usize,
    top: usize,
    height: gpui_kit::Pixels,
) -> (Range<usize>, f32, f32) {
    // A fractional scroll can expose one extra row. Keep both overscan
    // margins even when the window is taller than the usual 64-row batch.
    let visible = (height.as_f32() / ROW_HEIGHT).ceil() as usize;
    let batch = WINDOW_ROWS.max(visible.saturating_add(2 * OVERSCAN_ROWS + 1));
    let start = total
        .saturating_sub(batch)
        .min(top.saturating_sub(OVERSCAN_ROWS));
    let end = start.saturating_add(batch).min(total);
    (
        start..end,
        start as f32 * ROW_HEIGHT,
        total.saturating_sub(end) as f32 * ROW_HEIGHT,
    )
}

/// How many stacked folders the tree has room for.
///
/// Legacy measures the tree's own viewport and keeps eight pixels clear at the top.
/// The tree is drawn under a tab strip and its padding, neither of which is the
/// tree's own box, and the tree's box is what the stack is laid inside and clipped by
/// — which is what keeps a deep chain from covering the rows it names rather than this
/// number. The caller passes the scroller's own bounds, which is where the tree was a
/// frame ago, the same one-frame-old reading its offset is.
pub(crate) fn stack_room(window_height: gpui_kit::Pixels) -> usize {
    ((window_height.as_f32() - 8.).max(0.) / ROW_HEIGHT).floor() as usize
}

/// One folder of the stack drawn over the tree.
///
/// The name is a button that brings the folder back into view, which is the whole point
/// of the stack: without it a tree deep enough to need one has no way back up. The row
/// the folder is drawn on is its own top-level ancestor, so scrolling there leaves the
/// whole chain below it on screen — Legacy's `index - depth`.
///
/// The row carries its own click and its fold carries its own, which is the part that
/// used to be missing: a stack drawn over the rows it names had no hitbox of its own, so
/// a click on a stacked folder's name landed on the row hidden underneath it and opened
/// that one instead — measured on `src/nested/f12.txt`, a file scrolled off the top of
/// the tree. Legacy's own note is the rule: the sticky rows keep their own clicks.
fn sticky_row(
    ancestor: &Ancestor,
    checkout: &str,
    width: gpui_kit::Pixels,
    gap: f32,
    weak: gpui_kit::WeakEntity<TerminalWindow>,
    roles: Roles,
) -> AnyElement {
    let path = ancestor.path.clone();
    let name = ancestor.name.clone();
    let depth = ancestor.depth;
    let index = ancestor.index;
    let indent = px(tree_inset(depth));
    let menu = path_menu(checkout, &path, true, &weak);
    let reveal = weak.clone();
    let fold_checkout = checkout.to_owned();
    row_chrome(
        div()
            .id(format!("file-stack-{path}"))
            .flex()
            .items_center()
            .min_w(width)
            .gap(px(gap))
            .h(px(ROW_HEIGHT))
            .pl(indent)
            .pr(px(INSET))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(FOLD_SLOT))
                    .child(Icon::new(IconName::ChevronDown)),
            )
            .child(file_icons::element(
                format!("file-stack-icon-{path}"),
                &name,
                true,
                px(ICON),
                &roles,
            ))
            .child(
                div()
                    .id(format!("file-stack-name-{path}"))
                    .test_support()
                    .flex_1()
                    .whitespace_nowrap()
                    .text_color(roles.text)
                    .child(name.clone()),
            )
            .child(fold_control(
                format!("file-stack-fold:{path}"),
                format!("Collapse {name}"),
                indent,
                move |_, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        app.collapse_directory(&fold_checkout, &path);
                        cx.notify();
                    });
                },
            ))
            // The row itself is the way back up, so the click is the row's and not
            // only the name's: a folder is 16 pixels of indent wide before it says
            // anything, and that indent is part of what is being pointed at.
            .on_click(move |_, _, cx| {
                // This row is drawn over the rows it names, and the ones it covers
                // are still under the pointer: without this the same click would
                // also be answered by the file hidden underneath it.
                cx.stop_propagation();
                // The folder's own top-level ancestor: scrolling there leaves the
                // whole chain between it and the tree's root on screen. The offset
                // is set outright rather than aimed at a row, because a row's index
                // depends on the window being drawn and this does not.
                // The offset counts downwards, so bringing a folder to the top
                // of the tree is that many pixels from it.
                let target = index.saturating_sub(depth) as f32 * ROW_HEIGHT;
                let _ = reveal.update(cx, |app, _| {
                    app.frame
                        .files_scroll
                        .set_offset(point(px(0.), px(-target)));
                });
            }),
        roles,
        false,
    )
    .context_menu(menu)
    .into_any_element()
}

/// How many diff reads may exist at once.
///
/// `count_sweep`'s rule applied to one view: enough to overlap the Git reads,
/// few enough that a worktree with three hundred changed files cannot fork three
/// hundred `git diff` processes the moment somebody opens the change set.
const DIFF_CONCURRENCY: usize = 4;

/// How many more may be waiting for a slot at the same time.
///
/// Bounded too, because the queue is what a burst of expansions turns into. A
/// refusal is not a failure: the read is simply not wanted yet, and the row
/// says so and offers Retry rather than pretending something is on its way.
const DIFF_QUEUE_LIMIT: usize = 32;

/// One diff read, resolved against the checkout that asked for it.
struct DiffWork {
    key: (String, String),
    token: u64,
    path: String,
    repo: Repo,
    checkout: Checkout,
    /// The origin the read was asked for, so a read that is on its way when the
    /// origin changes answers about the change set it was asked about.
    origin: muster_core::navigation::DiffOrigin,
    status_diff: Option<StatusDiff>,
}

/// The diff reads this window wants, and how many are running.
///
/// Three rules, and each answers one way this used to fork without limit. A
/// read runs in the order it was wanted and only while a slot is free, so the
/// number of live reads is the limit and nothing else. A read whose generation
/// has moved on is dropped instead of run, so a refresh cannot double up on a
/// path another read is already carrying. And a read that has started keeps its
/// slot until it actually finishes, so an answer nobody is waiting for still
/// costs what an answer somebody is waiting for costs.
#[derive(Default)]
pub(crate) struct DiffQueue {
    waiting: VecDeque<DiffWork>,
    running: usize,
}

impl DiffQueue {
    /// Want `work`, unless too much is already waiting.
    fn want(&mut self, work: DiffWork) -> bool {
        if self.waiting.len() >= DIFF_QUEUE_LIMIT {
            return false;
        }
        self.waiting.push_back(work);
        true
    }

    /// The next read that is still wanted, or `None` while the slots are full.
    fn take(&mut self, wanted: &HashMap<(String, String), u64>) -> Option<DiffWork> {
        // A read whose generation has moved on is not work anybody is waiting
        // for, and a queue padded with it is a queue that cannot answer: it is
        // dropped here rather than stepped over later, so collapsing a row
        // gives its room back at once.
        self.waiting
            .retain(|work| wanted.get(&work.key) == Some(&work.token));
        if self.running >= DIFF_CONCURRENCY {
            return None;
        }
        // Pushed last: a pump that hands out nothing has started nothing, so it
        // must not spend a slot. A slot spent here is one a wanted read can
        // never have.
        let work = self.waiting.pop_front()?;
        self.running += 1;
        Some(work)
    }

    /// A read finished, whether or not anybody wanted its answer.
    fn finished(&mut self) {
        self.running = self.running.saturating_sub(1);
    }

    /// Stop wanting one path. A read already running still finishes.
    pub(crate) fn forget(&mut self, key: &(String, String)) {
        self.waiting.retain(|work| &work.key != key);
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        self.running
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

/// Whether a checkout-relative path is `directory` or sits under it.
///
/// The prefix has to carry the separator: `src` is not an ancestor of `src-tauri`,
/// and a plain `starts_with` would collapse one when the other closed. The root
/// is spelled as the empty path, and everything is under it.
pub(crate) fn within(candidate: &str, directory: &str) -> bool {
    directory.is_empty()
        || candidate
            .strip_prefix(directory)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// What the tree is drawn from.
///
/// The four collections and the checkout they belong to travel together everywhere the
/// walk goes, and passing them one at a time is how a caller ends up pairing one
/// checkout's listings with another's expansion.
pub(crate) struct TreeSource<'a> {
    pub(crate) checkout: &'a str,
    pub(crate) entries: &'a HashMap<(String, String), Vec<muster_core::files::FileEntry>>,
    pub(crate) loading: &'a HashSet<(String, String)>,
    pub(crate) errors: &'a HashMap<(String, String), String>,
    pub(crate) expanded: &'a HashSet<(String, String)>,
    /// This checkout's changed files by path, or nothing while Git has not answered.
    pub(crate) statuses: Option<&'a StatusIndex>,
}

/// A folder is empty only after its successful listing arrived; an unread folder
/// keeps its disclosure control so it can be opened.
fn listed_directory_is_empty(
    entries: &HashMap<(String, String), Vec<muster_core::files::FileEntry>>,
    key: &(String, String),
) -> bool {
    entries.get(key).is_some_and(Vec::is_empty)
}

/// Every visible row of the tree, in the order it is drawn.
///
/// A directory that is still answering contributes a note where its children would be,
/// at the depth it would have shown them at, and stands in for them until it answers.
/// That is Legacy's arrangement, and it is why a folder being opened cannot move the
/// rows around it: a note drawn outside the list takes its height from the box above it
/// and moves everything under it every time a folder is opened.
fn flatten<'a>(
    source: &TreeSource<'a>,
    directory: &(String, String),
    depth: usize,
    ancestors: Rc<[Ancestor]>,
    rows: &mut Vec<TreeRow<'a>>,
) {
    let Some(children) = source.entries.get(directory) else {
        return;
    };
    for entry in children {
        let index = rows.len();
        // One key per folder rather than one per row. Only a folder can be open,
        // answering or failed, so the key those three are read under is not worth
        // building for a file, and a tree is mostly files.
        let key = entry
            .directory
            .then(|| (source.checkout.to_owned(), entry.path.clone()));
        let open = key
            .as_ref()
            .is_some_and(|key| source.expanded.contains(key));
        // One chain per open folder, shared by every row under it, so a tree of any
        // depth costs one allocation per folder rather than one per row.
        let chain: Rc<[Ancestor]> = if open {
            let mut chain = ancestors.to_vec();
            chain.push(Ancestor {
                path: entry.path.clone(),
                name: entry.name.clone(),
                depth,
                index,
            });
            chain.into()
        } else {
            ancestors.clone()
        };
        rows.push(TreeRow::Entry {
            entry,
            depth,
            ancestors: chain.clone(),
        });
        if !open {
            continue;
        }
        let Some(key) = key else {
            continue;
        };
        if source.loading.contains(&key) {
            rows.push(TreeRow::Note {
                path: &entry.path,
                message: "Loading folder…",
                depth: depth + 1,
                ancestors: chain.clone(),
            });
            continue;
        }
        if let Some(error) = source.errors.get(&key) {
            rows.push(TreeRow::Note {
                path: &entry.path,
                message: error,
                depth: depth + 1,
                ancestors: chain.clone(),
            });
            continue;
        }
        flatten(source, &key, depth + 1, chain, rows);
    }
}

/// Everything a render of the tree works out before it builds a row.
///
/// The widest row, even off screen, sets the scrollbar's extent. Each
/// visible row keeps its own intrinsic width so a long sibling never pushes
/// the Git totals for a short name off the right edge.
pub(crate) struct PreparedTree<'a> {
    pub(crate) rows: Vec<TreeRow<'a>>,
    pub(crate) widest: f32,
    gap: f32,
    row_widths: Vec<f32>,
    /// What Git did to each path of this checkout, which every row reads as it is
    /// built rather than by scanning every changed file once per row.
    pub(crate) statuses: Option<&'a StatusIndex>,
}

/// One render's whole preparation, from the window's own collections to the rows
/// it is about to draw.
///
/// Nothing here is copied on the way in: the listings, the folders that are open,
/// the ones still answering and the ones that failed are read where they already
/// are, because a parent render repeats this on every frame the tree is on screen
/// and none of it changes between two of them.
///
/// Deliberately the whole tree and not the window of it: the rows that were not
/// built are still there as space above and below, so the scrollbar is the whole
/// tree's and not the window's.
pub(crate) fn prepare_tree<'a>(
    source: &TreeSource<'a>,
    widths: &mut WidthCache,
    window: &gpui_kit::Window,
    panel_width: f32,
) -> PreparedTree<'a> {
    let mut rows = Vec::new();
    let root = (source.checkout.to_owned(), String::new());
    flatten(source, &root, 0, Rc::new([]), &mut rows);
    // The same gap drives the width calculation, ordinary rows and pinned folders.
    let gap = if panel_width < 260. {
        COMPACT_TREE_GAP
    } else {
        TREE_GAP
    };
    let row_widths = rows
        .iter()
        .map(|row| {
            let (depth, name, status) = match row {
                TreeRow::Entry { entry, depth, .. } => (
                    *depth,
                    entry.name.as_str(),
                    status_of(source.statuses, &entry.path),
                ),
                TreeRow::Note { message, depth, .. } => (*depth, *message, &NO_CHANGE),
            };
            row_width(widths, window, depth, name, status, gap)
        })
        .collect::<Vec<_>>();
    let widest = row_widths.iter().copied().fold(0., f32::max);
    PreparedTree {
        rows,
        gap,
        widest,
        row_widths,
        statuses: source.statuses,
    }
}

impl crate::app::FilesPanel {
    pub(crate) fn release_checkout(&mut self, id: &str) {
        self.diff_totals.remove(id);
        self.file_request.retain(|(owner, _), _| owner != id);
        self.file_entries.retain(|(owner, _), _| owner != id);
        self.file_loading.retain(|(owner, _)| owner != id);
        self.file_errors.retain(|(owner, _), _| owner != id);
        self.expanded_files.retain(|(owner, _)| owner != id);
        self.external_notices.retain(|(owner, _), _| owner != id);
        self.selected_file.remove(id);
        self.git_diff_request.retain(|(owner, _), _| owner != id);
        self.git_diff.retain(|(owner, _), _| owner != id);
        self.diff_images.retain(|(owner, _), _| owner != id);
        self.git_diff_errors.retain(|(owner, _), _| owner != id);
        // Running workers still own their slots until they report back.
        self.diff_queue.waiting.retain(|work| work.key.0 != id);
    }
}

impl TerminalWindow {
    pub(super) fn request_directory(
        &mut self,
        repo: Repo,
        checkout: Checkout,
        path: String,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let checkout_id = checkout.id.clone();
        let key = (checkout_id.clone(), path.clone());
        let token = self.files_panel.next_file_request;
        self.files_panel.next_file_request += 1;
        self.files_panel.file_request.insert(key.clone(), token);
        self.files_panel.file_loading.insert(key.clone());
        self.files_panel.file_errors.remove(&key);
        let worker = cx
            .background_executor()
            .spawn(async move { muster_core::files::list_directory(&repo, &checkout, &path) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, _, cx| {
                if app.files_panel.file_request.get(&key) != Some(&token) {
                    cx.notify();
                    return;
                }
                app.files_panel.file_loading.remove(&key);
                match result {
                    Ok(entries) => {
                        app.files_panel.file_errors.remove(&key);
                        // A directory collapsed while its listing was in flight keeps
                        // nothing: the answer is dropped with it, so a tree walked wide
                        // and closed again does not stay resident. The root is never
                        // "expanded" — it is what everything else hangs from — so it
                        // always keeps its listing.
                        //
                        // Only *this* directory is judged. Clearing every other expansion
                        // on arrival is what made opening a nested folder collapse
                        // everything above it: the subtree you were walking disappeared
                        // the moment its child finished loading.
                        if key.1.is_empty() || app.files_panel.expanded_files.contains(&key) {
                            app.files_panel.file_entries.insert(key, entries);
                        }
                    }
                    Err(error) => {
                        app.files_panel.file_errors.insert(key.clone(), error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn request_document(
        &mut self,
        repo: Repo,
        checkout: Checkout,
        path: String,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.request_document_with(repo, checkout, path, ViewOpen::Keep, window, cx);
    }

    pub(crate) fn request_document_with(
        &mut self,
        repo: Repo,
        checkout: Checkout,
        path: String,
        mode: ViewOpen,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        // A second click may arrive while the first read is still pending.
        // Promote in place instead of resetting the editor or prompting to save.
        if self
            .document_pane
            .document_target
            .as_ref()
            .is_some_and(|(id, p)| id == &checkout.id && p == &path)
            && !self
                .document_pane
                .document_errors
                .contains_key(&(checkout.id.clone(), path.clone()))
        {
            if mode == ViewOpen::Keep {
                self.navigation
                    .keep_view(&checkout.id, ViewKind::Preview, &path);
                cx.notify();
            }
            return;
        }
        self.request_document_transition(
            Box::new(move |app, window, cx| {
                // A pending save may have delayed this transition past a Git
                // refresh. Only an existing buffer can open on a missing root.
                let Some(current) = app.navigation.checkout(&checkout.id) else {
                    return;
                };
                if current.is_missing {
                    if !app
                        .document_pane
                        .drafts
                        .contains_key(&(checkout.id.clone(), path.clone()))
                        || !app.navigation.select_retained_document(&checkout.id)
                    {
                        return;
                    }
                } else if app.navigation.active_checkout.as_ref() != Some(&checkout.id) {
                    if !app.navigation.select_checkout(&checkout.id) {
                        return;
                    }
                    app.persist();
                }
                app.request_document_now(repo, checkout, path, mode, window, cx);
            }),
            window,
            cx,
        );
    }

    fn request_document_now(
        &mut self,
        repo: Repo,
        checkout: Checkout,
        path: String,
        mode: ViewOpen,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_document(cx);
        let token = self.document_pane.document_request;
        let checkout_id = checkout.id.clone();
        self.document_pane.document_target = Some((checkout_id.clone(), path.clone()));
        self.register_view(
            ViewPin {
                checkout_id: checkout_id.clone(),
                kind: ViewKind::Preview,
                path: Some(path.clone()),
            },
            mode,
        );
        window.blur(cx);
        self.diff_pane.open_diff = None;
        self.frame.focus_pending = false;
        self.document_pane
            .document_errors
            .remove(&(checkout_id.clone(), path.clone()));
        let key = (checkout_id.clone(), path.clone());
        if let Some(draft) = self.document_pane.drafts.get(&key) {
            self.files_panel
                .selected_file
                .insert(checkout_id.clone(), path.clone());
            self.document_pane.open_document = Some((checkout_id, draft.preview.clone()));
            cx.notify();
            return;
        }
        self.files_panel.file_loading.insert(key.clone());
        let worker = cx
            .background_executor()
            .spawn(async move { read_document(&repo, &checkout, &path) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, _, cx| {
                if app.document_pane.document_request != token {
                    cx.notify();
                    return;
                }
                app.files_panel.file_loading.remove(&key);
                match result {
                    Ok(preview) => {
                        // A file the pane draws directly is a picture the
                        // application decodes and keeps, so it is admitted into
                        // the document's asset lifecycle here: the document that
                        // is showing it is what keeps it alive.
                        if let Some(image) = preview.image() {
                            app.document_pane.document_assets.admit(image.clone(), cx);
                        }
                        // The tree follows the last successful preview, not a
                        // pending decision, a loading target or a failed read.
                        if app.navigation.active_checkout.as_ref() == Some(&checkout_id) {
                            app.files_panel.selected_file.insert(key.0, key.1);
                        }
                        app.document_pane.open_document = Some((checkout_id, preview));
                    }
                    Err(error) => {
                        app.document_pane.open_document = None;
                        app.document_pane.document_errors.insert(key, error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn request_git_status(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.files_panel.git_status_running.contains(id) {
            // Coalesce new intent behind the in-flight snapshot instead of
            // losing refreshes, including Files → Changes.
            if let Some(token) = self.files_panel.git_status_request.get_mut(id) {
                *token = token.wrapping_add(1);
            }
            return;
        }
        let Some((repo, checkout)) = self.navigation.checkout_snapshot(id) else {
            return;
        };
        if repo.kind != RepoKind::Git {
            return;
        }
        self.files_panel.git_status_running.insert(id.to_owned());
        let token = self
            .files_panel
            .git_status_request
            .get(id)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        self.files_panel
            .git_status_request
            .insert(id.to_owned(), token);
        let key = id.to_owned();
        // The origin the read is asked for is the one the window is asking
        // about now, so a read that is on its way for another one is answered
        // by another read.
        let origin = self.diff_pane.diff_origin.clone();
        // Request metadata only for rows the bounded queue could accept.
        // A click after this snapshot still takes the independent read path.
        let requested = match &self.diff_pane.open_diff {
            Some((owner, Some(path))) if owner == id => HashSet::from([path.clone()]),
            Some((owner, None)) if owner == id => self
                .diff_pane
                .expanded_diffs
                .iter()
                .filter(|(owner, _)| owner == id)
                .take(DIFF_QUEUE_LIMIT + DIFF_CONCURRENCY)
                .map(|(_, path)| path.clone())
                .collect(),
            _ => HashSet::new(),
        };
        let worker = cx.background_executor().spawn(async move {
            muster_core::navigation::status_with_diffs(
                &repo,
                &checkout,
                origin,
                &requested,
                muster_core::navigation::GitReadBudget::new(Duration::from_secs(20)),
            )
        });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |app, cx| {
                app.files_panel.git_status_running.remove(&key);
                if app.files_panel.git_status_request.get(&key) != Some(&token) {
                    app.request_git_status(&key, cx);
                    return;
                }
                match result {
                    Ok((status, mut diffs)) => {
                        if status.requested_origin != app.diff_pane.diff_origin {
                            app.request_git_status(&key, cx);
                            return;
                        }
                        let paths: std::collections::HashSet<_> =
                            status.files.iter().map(|f| f.path.as_str()).collect();
                        app.diff_pane
                            .expanded_diffs
                            .retain(|(owner, path)| owner != &key || paths.contains(path.as_str()));
                        app.prune_viewed(&key, &paths);
                        app.accept_git_status(&key, status);
                        app.diff_pane
                            .prune_diff_cache(&mut app.files_panel, &app.navigation.viewed_diffs);
                        if let Some((owner, Some(path))) = app.diff_pane.open_diff.clone()
                            && owner == key
                        {
                            app.enqueue_file_diff(&owner, &path, true, diffs.remove(&path));
                            app.pump_diff_reads(cx);
                        }
                        // An expanded row only draws inside the central change
                        // set, so its diff is only worth reading there. Asking
                        // for them while nothing shows them would fork one Git
                        // read per expanded path in the workspace on a refresh
                        // nobody is waiting to look at.
                        if app
                            .diff_pane
                            .open_diff
                            .as_ref()
                            .is_some_and(|(owner, path)| owner == &key && path.is_none())
                        {
                            let expanded: Vec<_> = app
                                .diff_pane
                                .expanded_diffs
                                .iter()
                                .filter(|(owner, _)| owner == &key)
                                .cloned()
                                .collect();
                            for (owner, path) in expanded {
                                app.enqueue_file_diff(&owner, &path, true, diffs.remove(&path));
                                app.pump_diff_reads(cx);
                            }
                            app.refresh_viewed(&key);
                            app.pump_diff_reads(cx);
                        }
                        app.files_panel.git_status_errors.remove(&key);
                    }
                    Err(error) => {
                        // The answer the window already had is the answer it keeps:
                        // a read that failed says nothing new about the checkout, and
                        // a tree that emptied itself because a refresh failed would be
                        // reporting the failure as a clean checkout. The index follows
                        // the status it was built from, so it is kept with it.
                        app.files_panel.git_status_errors.insert(key.clone(), error);
                    }
                }
                // A checkout row may be waiting on exactly this read to learn
                // whether it has a change set. This is the only place that
                // answer arrives, so the decision is settled here.
                app.settle_row_choice(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Take a checkout's Git status as the answer, and index it for the file tree.
    ///
    /// One place accepts an answer and one place indexes it: the tree reads the
    /// index on every render it is on screen, and a status that arrived without one
    /// would leave the tree answering rows from a status it no longer holds.
    fn accept_git_status(&mut self, id: &str, status: muster_core::navigation::GitStatus) {
        self.files_panel
            .status_index
            .insert(id.to_owned(), status_index(&status));
        self.files_panel.git_status.insert(id.to_owned(), status);
    }

    pub(crate) fn request_file_diff(&mut self, id: &str, path: &str, cx: &mut Context<Self>) {
        self.enqueue_file_diff(id, path, false, None);
        self.pump_diff_reads(cx);
    }

    /// Close a folder from the tree row or from a stacked row: the same gesture.
    ///
    /// A collapsed directory keeps nothing but its name, and neither does anything under
    /// it — the subtree's listings, its pending reads and its failures all go with it.
    /// Keeping them is what made a tree walked wide and closed again stay resident, and
    /// come back open.
    pub(crate) fn collapse_directory(&mut self, checkout: &str, path: &str) {
        let key = (checkout.to_owned(), path.to_owned());
        if self.files_panel.expanded_files.remove(&key) {
            self.forget_subtree(&key);
        }
    }

    /// Forget everything the tree is holding for one directory and everything under it.
    ///
    /// `within` is what keeps a sibling like `src-tauri` out of `src`'s subtree, so this
    /// is one pass over each collection rather than a walk of the filesystem.
    fn forget_subtree(&mut self, key: &(String, String)) {
        let under = |other: &(String, String)| other.0 == key.0 && within(&other.1, &key.1);
        self.files_panel.expanded_files.retain(|open| !under(open));
        self.files_panel
            .file_entries
            .retain(|entry, _| !under(entry));
        self.files_panel
            .file_request
            .retain(|entry, _| !under(entry));
        self.files_panel.file_loading.retain(|entry| !under(entry));
        self.files_panel
            .file_errors
            .retain(|entry, _| !under(entry));
    }

    /// Hand a file or a folder of this checkout to the application this machine has
    /// for it, which is the only way a `.psd`, an `.mp4` or a `.png` opens at all.
    ///
    /// The path is resolved through the checkout before anything is spawned, so what
    /// is handed over is one canonical path proved to be inside the checkout, not a
    /// name that happened to be spelled like one. The opener's exit is read either
    /// way, because a row that stayed where it was looks exactly like one that
    /// opened something: the person who asked is told, or told it did not open.
    pub(crate) fn open_externally(
        &mut self,
        repo: Repo,
        checkout: Checkout,
        path: String,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let notice = (checkout.id.clone(), path.clone());
        self.files_panel.external_notices.remove(&notice);
        let worker = cx.background_executor().spawn(async move {
            let resolved = muster_core::files::external_path(&repo, &checkout, &path)?;
            muster_core::opener::open_path(&resolved)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, _, cx| {
                if let Err(error) = result
                    && app.navigation.checkout(&notice.0).is_some()
                {
                    app.files_panel.external_notices.insert(notice, error);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open a link the way [`Self::open_externally`] opens a file: handed to the
    /// opener as one argument, refused there if it is not a web address, and its
    /// exit read either way.
    ///
    /// A refusal is stated in the window's own toast rather than under
    /// the file tree: a link is read in the document pane and not in the
    /// inspector, and the pane can be read with Files not even selected. The
    /// opener still runs on the background executor, and only the statement of
    /// what it said comes back to the window.
    pub(crate) fn open_link(
        &mut self,
        url: String,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let worker = cx
            .background_executor()
            .spawn(async move { muster_core::opener::open_url(&url) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, _, cx| {
                if let Err(error) = result {
                    app.push_error(error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enqueue_file_diff(
        &mut self,
        id: &str,
        path: &str,
        refresh: bool,
        status_diff: Option<StatusDiff>,
    ) {
        let key = (id.to_owned(), path.to_owned());
        if (!refresh
            && self.files_panel.git_diff.contains_key(&key)
            && !self.files_panel.git_diff_errors.contains_key(&key))
            || self.files_panel.git_diff_request.contains_key(&key)
        {
            return;
        }
        let Some((repo, checkout)) = self.navigation.checkout_snapshot(id) else {
            return;
        };
        let token = self.files_panel.next_file_request;
        self.files_panel.next_file_request += 1;
        self.files_panel.git_diff_request.insert(key.clone(), token);
        // The failure that sent somebody here is answered by this read, so it
        // stops being drawn while the answer is on its way.
        self.files_panel.git_diff_errors.remove(&key);
        let wanted = self.files_panel.diff_queue.want(DiffWork {
            key: key.clone(),
            token,
            path: path.to_owned(),
            repo,
            checkout,
            origin: self.diff_pane.diff_origin.clone(),
            status_diff,
        });
        if !wanted {
            self.files_panel.git_diff_errors.insert(
                key.clone(),
                "Too many diffs are loading. Wait for a row to finish, then retry.".into(),
            );
            // The queue said no, so this path has no read behind it. Leaving the
            // request registered would draw a read that does not exist.
            self.files_panel.git_diff_request.remove(&key);
        }
    }

    fn next_diff_read(&mut self) -> Option<DiffWork> {
        loop {
            let queue = &mut self.files_panel.diff_queue;
            let work = queue.take(&self.files_panel.git_diff_request);
            if work.is_some() || queue.running >= DIFF_CONCURRENCY {
                return work;
            }
            // Folded marks use only spare slots, never the interactive waiting queue.
            let key = self.diff_pane.verify_viewed.pop_front()?;
            if self
                .diff_pane
                .open_diff
                .as_ref()
                .is_some_and(|(id, selected)| id == &key.0 && selected.is_none())
                && self.viewed_index(&key).is_some()
                && !self.diff_pane.expanded_diffs.contains(&key)
            {
                self.enqueue_file_diff(&key.0, &key.1, false, None);
            }
        }
    }

    /// Start as many wanted reads as there are free slots for.
    ///
    /// The queue is the only thing that hands work out, so this is the only
    /// place a `git diff` process is forked and the only place that decides how
    /// many may exist. A read that finishes pumps the next one, which is what
    /// makes the bound a bound rather than a batch.
    fn pump_diff_reads(&mut self, cx: &mut Context<Self>) {
        while let Some(work) = self.next_diff_read() {
            let key = work.key.clone();
            let token = work.token;
            if self
                .diff_pane
                .open_diff
                .as_ref()
                .is_some_and(|(id, path)| id == &key.0 && path.is_none())
                && !self.diff_pane.expanded_diffs.contains(&key)
                && (self.diff_pane.pending_viewed.contains(&key)
                    || self.viewed_index(&key).is_some())
            {
                let worker = cx.background_executor().spawn(async move {
                    muster_core::navigation::file_diff_revision(
                        &work.repo,
                        &work.checkout,
                        &work.path,
                        work.origin,
                        muster_core::navigation::GitReadBudget::new(Duration::from_secs(20)),
                    )
                });
                cx.spawn(async move |view, cx| {
                    let result = worker.await;
                    let _ = view.update(cx, |app, cx| {
                        app.files_panel.diff_queue.finished();
                        if app.files_panel.git_diff_request.get(&key) == Some(&token) {
                            app.files_panel.git_diff_request.remove(&key);
                            if app.accept_viewed_revision(
                                &key,
                                result.as_deref().map_err(String::as_str),
                                cx,
                            ) {
                                // The reader opened this row during the lightweight check.
                                app.enqueue_file_diff(&key.0, &key.1, false, None);
                            }
                            cx.notify();
                        }
                        app.pump_diff_reads(cx);
                    });
                })
                .detach();
                continue;
            }
            let previous = self
                .files_panel
                .diff_images
                .get(&key)
                .map(|images| images.read(cx).source_ids());
            let worker = cx.background_executor().spawn(async move {
                let within = muster_core::navigation::GitReadBudget::new(Duration::from_secs(20));
                let (diff, sources) = match work.status_diff {
                    Some(row) => row.read_with_images(&work.repo, &work.checkout, within),
                    None => muster_core::navigation::file_diff_with_images(
                        &work.repo,
                        &work.checkout,
                        &work.path,
                        work.origin,
                        within,
                    ),
                }?;
                let images = crate::diff::ImageComparison::refresh(sources, previous);
                Ok::<_, String>((diff, images))
            });
            cx.spawn(async move |view, cx| {
                let result = worker.await;
                let _ = view.update(cx, |app, cx| {
                    app.files_panel.diff_queue.finished();
                    if app.files_panel.git_diff_request.get(&key) == Some(&token) {
                        app.files_panel.git_diff_request.remove(&key);
                        let revision = result.as_ref().map(|(diff, _)| diff.revision.as_str()).map_err(String::as_str);
                        if !app.accept_viewed_revision(&key, revision, cx) {
                            app.pump_diff_reads(cx);
                            cx.notify();
                            return;
                        }
                        match result {
                            Ok((mut diff, images)) => {
                                let bytes = |diff: &muster_core::navigation::FileDiff| {
                                    diff.patch.len() + diff.syntax_sources.as_ref().map_or(0, |sources| sources.iter().map(|source| source.len()).sum::<usize>())
                                };
                                let retained: usize = app.files_panel.git_diff.iter().filter(|(cached, _)| *cached != &key).map(|(_, diff)| bytes(diff)).sum();
                                if retained.saturating_add(bytes(&diff)) > crate::diff::MAX_RETAINED_PATCH_BYTES {
                                    // Optional parse context must not evict a reviewable patch.
                                    diff.syntax_sources = None;
                                }
                                if retained.saturating_add(bytes(&diff)) > crate::diff::MAX_RETAINED_PATCH_BYTES {
                                    app.files_panel.git_diff_errors.insert(key.clone(), "Too many expanded diffs. Collapse another file or open this change individually.".into());
                                    app.pump_diff_reads(cx);
                                    cx.notify();
                                    return;
                                }
                                if let crate::diff::ImageUpdate::Replace(images) = images {
                                    app.files_panel.diff_images.remove(&key);
                                    if let Some(images) = images {
                                        let retained = app.files_panel.diff_images.values().map(|entry| entry.read(cx).bytes()).sum::<usize>();
                                        if images.fits_with(retained) {
                                            app.files_panel.diff_images.insert(key.clone(), images.retain(cx));
                                        }
                                    }
                                }
                                app.files_panel.git_diff.insert(key.clone(), diff);
                                app.files_panel.git_diff_errors.remove(&key);
                            }
                            Err(error) => {
                                app.files_panel.git_diff_errors.insert(key.clone(), error);
                            }
                        }
                    }
                    app.pump_diff_reads(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn files_tabs(
        &self,
        checkout_id: &str,
        repo: &Repo,
        files_tab: bool,
        layout: PanelLayout,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let width = self.inspector_width(cx);
        let mut tabs = panel_tabs(roles);
        tabs = tabs.child(inspector_tab(
            "inspector-files",
            "Files",
            None,
            files_tab,
            roles,
            cx.listener(|app, _, _, cx| {
                app.files_panel.inspector_tab = InspectorTab::Files;
                cx.notify();
            }),
        ));
        if repo.kind == RepoKind::Git {
            let id = checkout_id.to_owned();
            let count = self
                .files_panel
                .git_status
                .get(&id)
                .map(|s| s.files.len())
                .unwrap_or(0);
            tabs = tabs.child(inspector_tab(
                "inspector-changes",
                "Changes",
                (count > 0).then_some(count),
                !files_tab,
                roles,
                cx.listener(move |app, _, _, cx| {
                    app.files_panel.inspector_tab = InspectorTab::Changes;
                    app.request_git_status(&id, cx);
                    cx.notify();
                }),
            ));
        }
        // Move points to the destination; Hide points to the current position.
        let (move_icon, move_label, hide_icon) = match layout {
            PanelLayout::Side => (
                IconName::PanelBottom,
                "Move Files and Changes below the sidebar",
                IconName::PanelRightClose,
            ),
            PanelLayout::Below => (
                IconName::PanelRight,
                "Move Files and Changes to its own panel",
                IconName::PanelBottomClose,
            ),
        };
        let hide_label = "Hide Files and Changes";
        let can_find = files_tab && PaletteAction::FindFiles.target(self).is_some();
        // The narrow and stacked layouts keep all actions on the strip.
        let labeled = width >= 260. && layout == PanelLayout::Side;
        let header = panel_header_row(tabs)
            .when(can_find && !labeled, |row| {
                row.child(Self::find_files_button(false, cx))
            })
            .child(
                panel_action("inspector-layout")
                    .icon(move_icon)
                    .accessibility_label(move_label)
                    .resting_tooltip(move_label)
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_panel_layout(cx))),
            )
            .child(
                panel_action("inspector-hide")
                    .icon(hide_icon)
                    .accessibility_label(hide_label)
                    .resting_tooltip(hide_label)
                    .on_click(cx.listener(|app, _, window, cx| app.hide_files_panel(window, cx))),
            );
        panel_header(roles, header).when(can_find && labeled, |strip| {
            strip.child(
                div()
                    .flex()
                    .px(px(INSET))
                    .pt(px(2.))
                    .pb(px(6.))
                    .child(Self::find_files_button(true, cx)),
            )
        })
    }

    fn find_files_button(labeled: bool, cx: &mut Context<Self>) -> Button {
        panel_action("inspector-find-files")
            .when(!labeled, |button| button.icon(IconName::Search))
            .when(labeled, |button| {
                let roles = Roles::of(cx);
                button
                    .w_full()
                    .h(px(CONTROL_HEIGHT))
                    .border_1()
                    .border_color(roles.border_strong)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(TREE_GAP))
                            .px(px(INSET))
                            .text_size(px(12.))
                            .text_color(roles.text_muted)
                            .child(Icon::new(IconName::Search).size(px(ICON)))
                            .child("Find files…"),
                    )
            })
            .accessibility_label("Find files")
            .resting_tooltip("Find files…")
            .on_click(cx.listener(|app, _, window, cx| {
                if app.commands_available(window, cx) {
                    PaletteAction::FindFiles.run_shortcut(app, window, cx);
                }
            }))
    }

    fn all_changes_row(
        &self,
        checkout_id: &str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all_selected = self
            .diff_pane
            .open_diff
            .as_ref()
            .is_some_and(|(id, path)| id.as_str() == checkout_id && path.is_none());
        let id = checkout_id.to_owned();
        let weak = cx.weak_entity();
        row_chrome(
            div()
                .id("all-changes")
                .flex()
                .items_center()
                .relative()
                .h(px(ROW_HEIGHT))
                .gap(px(TREE_GAP))
                .px(px(INSET))
                .text_color(roles.text)
                .child(Icon::new(IconName::SquareArrowOutUpRight).size(px(ICON)))
                .child(div().flex_1().min_w_0().truncate().child("All changes"))
                .child(
                    div()
                        .flex_none()
                        .text_color(roles.text_muted)
                        .text_size(px(11.))
                        .child(crate::app::ALL_CHANGES_HINT),
                )
                .child(row_control(
                    "all-changes",
                    "All changes".to_owned(),
                    None,
                    all_selected,
                    None,
                    move |_, window, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            app.request_open_changes(&id, None, window, cx)
                        });
                    },
                )),
            roles,
            all_selected,
        )
        .into_any_element()
    }

    fn changes_list_section(
        &self,
        status: &muster_core::navigation::GitStatus,
        checkout_id: &str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // In a short split a separate heading would take the only visible
        // row. Keep the directory beside each filename instead.
        let inline = self.short_inspector(cx);
        let rows = change_rows(&status.files, inline);
        let id = checkout_id.to_owned();
        let weak = cx.weak_entity();
        // Keep only indices for offscreen files. Like the review list, borrow
        // the current checkout's data for the visible range, never for a click.
        let list = gpui_kit::uniform_list("changes-list", rows.len(), move |range, _, cx| {
            let Some(view) = weak.upgrade() else {
                return Vec::new();
            };
            let app = view.read(cx);
            let Some(status) = app.files_panel.git_status.get(&id) else {
                return Vec::new();
            };
            range
                .filter_map(|row| match rows[row] {
                    ChangeRow::Directory(index) => {
                        let file = status.files.get(index)?;
                        let (directory, _) = change_path(&file.path);
                        // A later run can return to the same parent, including root.
                        Some(
                            div()
                                .id(format!("change-heading-{}", file.path))
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .child(
                                    div()
                                        .id(format!("change-group-{directory}"))
                                        .test_support()
                                        .relative()
                                        .flex()
                                        .items_center()
                                        .size_full()
                                        .px(px(INSET))
                                        .text_size(px(11.))
                                        .text_color(roles.text_muted)
                                        .child(
                                            div().min_w_0().truncate().child(directory.to_owned()),
                                        )
                                        .resting_tooltip(directory.to_owned()),
                                )
                                .into_any_element(),
                        )
                    }
                    ChangeRow::File { index, context } => {
                        let file = status.files.get(index)?;
                        let selected =
                            app.diff_pane
                                .open_diff
                                .as_ref()
                                .is_some_and(|(owner, path)| {
                                    owner == &id && path.as_ref() == Some(&file.path)
                                });
                        Some(change_file_row(file, context, &id, selected, &weak, roles))
                    }
                })
                .collect::<Vec<_>>()
        })
        .flex_1()
        .min_h_0()
        .w_full();
        div()
            .flex_1()
            .min_h(px(if inline {
                ROW_HEIGHT
            } else {
                2. * ROW_HEIGHT + 8.
            }))
            .flex()
            .flex_col()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .when(!inline, |list| list.py(px(4.)))
            .child(list)
            .into_any_element()
    }

    // A click can outlive the frame that supplied the inspector's checkout.
    fn inspector_review_available(&self, checkout: &str) -> bool {
        self.navigation.active_checkout.as_deref() == Some(checkout)
            && !self.navigation.archived.contains(checkout)
            && self.navigation.repos.iter().any(|repo| {
                repo.kind == RepoKind::Git
                    && repo.checkouts.iter().any(|item| {
                        item.id == checkout && item.repo_id == repo.id && !item.is_missing
                    })
            })
    }

    fn inspector_review_is_open(&self, checkout: &str) -> bool {
        self.diff_pane
            .open_diff
            .as_ref()
            .is_some_and(|(owner, _)| owner == checkout)
    }

    fn review_entry(
        note: &muster_core::review::ReviewNote,
        checkout: &str,
        view: &gpui_kit::WeakEntity<TerminalWindow>,
        roles: Roles,
    ) -> AnyElement {
        let name = note.path.rsplit('/').next().unwrap_or(&note.path);
        let side = note.side.as_str();
        let mut location = format!("{side} {}", note.line_start);
        if let Some(end) = note.line_end {
            location.push_str(&format!("–{end}"));
        }
        if note.outdated {
            location.push_str(" · Outdated");
        }
        if note.content.is_suggestion() {
            location.push_str(" · Suggestion");
        }
        let snippet: String = note
            .content
            .as_str()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(96)
            .collect();
        let label = format!("{} · {location}: {snippet}", note.path);
        let checkout = checkout.to_owned();
        let weak = view.clone();
        let id = note.id.clone();
        div()
            .id(format!("review-entry-{id}"))
            .relative()
            .w_full()
            .h(px(Self::REVIEW_ROW_HEIGHT))
            .px_2()
            .flex()
            .flex_col()
            .justify_center()
            .hover(|style| style.bg(roles.hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(roles.text)
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if note.outdated {
                                roles.status.warning
                            } else {
                                roles.text_muted
                            })
                            .child(location),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(roles.text_muted)
                    .child(snippet),
            )
            .child(row_control(
                format!("review-entry-open-{id}"),
                label.clone(),
                Some(label),
                false,
                None,
                move |_, window, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        if !app.inspector_review_available(&checkout) {
                            return;
                        }
                        app.request_note(&checkout, &id, window, cx);
                    });
                },
            ))
            .into_any_element()
    }

    const REVIEW_ROW_HEIGHT: f32 = 46.;

    /// Project the diff's explicit Copy review command, never its mutable default.
    fn changes_review_output(
        &self,
        checkout_id: &str,
        included: usize,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::component::Disableable;

        let checkout = checkout_id.to_owned();
        let busy = self.review.output_busy();
        let label = match included {
            0 => "Copy review".to_owned(),
            1 => "Copy review · 1 note".to_owned(),
            count => format!("Copy review · {count} notes"),
        };
        let mut help = if busy {
            "Review operation in progress."
        } else if included == 0 {
            "Include outdated notes in the diff to copy them."
        } else {
            "Copying completes only the included notes."
        }
        .to_owned();
        if self
            .review
            .composer
            .as_ref()
            .is_some_and(|draft| draft.checkout_id == checkout_id)
        {
            help.push_str(" Unsaved edits aren’t included.");
        }

        div()
            .id("changes-review-output")
            .test_support()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p(px(INSET))
            .border_t_1()
            .border_color(roles.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child("Review output"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(roles.text_muted)
                            .child("Markdown"),
                    ),
            )
            .child(
                div()
                    .id("changes-review-help")
                    .test_support()
                    .aria_label(help.clone())
                    .text_xs()
                    .text_color(roles.text_muted)
                    .child(help),
            )
            .child(
                Button::new("changes-copy-review")
                    .small()
                    .w_full()
                    .icon(IconName::Copy)
                    .accessibility_label(label.clone())
                    .label(label)
                    .disabled(busy || included == 0)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.inspector_review_available(&checkout)
                            && app.inspector_review_is_open(&checkout)
                        {
                            // The export path rechecks busy state and snapshots eligible notes.
                            if app.review.notes_for(&checkout, None) > 0 {
                                app.copy_review(window, cx);
                            }
                        }
                    })),
            )
            .into_any_element()
    }

    /// The list and output are siblings in the Changes scroll region. The list
    /// owns its own wheel events; the footer must not shrink the last row away.
    fn changes_review_notes(
        &self,
        checkout_id: &str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use gpui_kit::component::Disableable;

        let saved = self.review.notes.get(checkout_id).map_or(0, Vec::len);
        if saved == 0 || !self.inspector_review_available(checkout_id) {
            return Vec::new();
        }
        let included = self.review.notes_for(checkout_id, None);
        let summary = crate::diff::review_note_summary(saved, included);
        let open = self.inspector_review_is_open(checkout_id);
        let collapsed = self.files_panel.review_notes_collapsed;
        let compact = self.short_inspector(cx);
        let header = Button::new("changes-review-toggle")
            .ghost()
            .xsmall()
            .compact()
            .icon(if collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .min_w_0()
            .max_w_full()
            .aria_expanded(!collapsed)
            .accessibility_label(format!("Review notes: {summary}"))
            .label(if compact { "Notes" } else { "Review notes" })
            .resting_tooltip(if collapsed {
                "Show review notes"
            } else {
                "Hide review notes"
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.files_panel.review_notes_collapsed = !app.files_panel.review_notes_collapsed;
                if app.files_panel.review_notes_collapsed {
                    app.frame.changes_scroll.set_offset(point(px(0.), px(0.)));
                } else {
                    // Bring the expanded notes into view even at minimum height.
                    app.frame.changes_scroll.scroll_to_bottom();
                }
                cx.notify();
            }));
        const TOGGLE_HEIGHT: f32 = 22.;
        const SUMMARY_HEIGHT: f32 = 16.;
        let summary_height = if compact { 0. } else { SUMMARY_HEIGHT };
        let min_list_height = if collapsed {
            0.
        } else {
            Self::REVIEW_ROW_HEIGHT
        };
        let mut section = div()
            .border_t_1()
            .border_color(roles.border)
            .flex()
            .flex_col()
            .max_h(gpui_kit::relative(0.45))
            .min_h(px(1. + TOGGLE_HEIGHT + summary_height + min_list_height))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .h(px(TOGGLE_HEIGHT))
                    .child(header)
                    .when(compact, |row| {
                        row.child(
                            div()
                                .id("changes-compact-summary")
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(roles.text_muted)
                                .child(summary.clone())
                                .resting_tooltip(summary.clone()),
                        )
                    })
                    .when(!open, |row| {
                        let checkout = checkout_id.to_owned();
                        row.child(
                            Button::new("changes-open-review")
                                .xsmall()
                                .compact()
                                .icon(IconName::SquareArrowOutUpRight)
                                .accessibility_label("Open review")
                                .resting_tooltip("Open review")
                                .disabled(self.review.output_busy())
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if app.inspector_review_available(&checkout)
                                        && !app.inspector_review_is_open(&checkout)
                                        && !app.review.output_busy()
                                        && app
                                            .review
                                            .notes
                                            .get(&checkout)
                                            .is_some_and(|notes| !notes.is_empty())
                                    {
                                        app.request_open_changes(&checkout, None, window, cx);
                                    }
                                })),
                        )
                    }),
            )
            .when(!compact, |section| {
                section.child(
                    div()
                        .flex_none()
                        .h(px(SUMMARY_HEIGHT))
                        .px(px(INSET))
                        .line_height(px(SUMMARY_HEIGHT))
                        .truncate()
                        .text_xs()
                        .text_color(roles.text_muted)
                        .child(summary),
                )
            });
        if !collapsed {
            let checkout = checkout_id.to_owned();
            let view = cx.weak_entity();
            let list = gpui_kit::uniform_list(
                format!("review-notes-{checkout_id}"),
                saved,
                move |range, _, cx| {
                    let Some(app) = view.upgrade() else {
                        return Vec::new();
                    };
                    let Some(notes) = app.read(cx).review.notes.get(&checkout) else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|index| notes.get(index))
                        .map(|note| Self::review_entry(note, &checkout, &view, roles))
                        .collect::<Vec<_>>()
                },
            )
            .w_full()
            .min_h_0()
            .h(px(Self::REVIEW_ROW_HEIGHT * saved.min(3) as f32));
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(list),
            );
        }
        let mut sections = vec![section.into_any_element()];
        if open {
            sections.push(self.changes_review_output(checkout_id, included, roles, cx));
        }
        sections
    }

    fn changes_body(
        &mut self,
        checkout_id: &str,
        repo: &Repo,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if repo.kind != RepoKind::Git {
            return div()
                .px_3()
                .child("Changes are available for Git checkouts only.")
                .into_any_element();
        }
        if !self.files_panel.git_status.contains_key(checkout_id)
            && !self.files_panel.git_status_errors.contains_key(checkout_id)
            && !self.files_panel.git_status_running.contains(checkout_id)
        {
            self.request_git_status(checkout_id, cx);
        }
        let all_changes = self.all_changes_row(checkout_id, roles, cx);
        // A short stack may not fit a single row of each list. Keep the tabs
        // fixed and let the body scroll between sections. Each list consumes
        // its own wheel events so scrolling files doesn't also move the notes.
        let mut body = div()
            .id("changes-body")
            .overflow_y_scroll()
            .track_scroll(&self.frame.changes_scroll)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .py(px(2.))
            .child(all_changes);
        if let Some(error) = self.files_panel.git_status_errors.get(checkout_id) {
            let id = checkout_id.to_owned();
            body = body
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .text_color(roles.status.warning)
                        .child(error.clone()),
                )
                .child(
                    Button::new("retry-status")
                        .ghost()
                        .small()
                        .label("Retry")
                        .on_click(
                            cx.listener(move |app, _, _, cx| app.request_git_status(&id, cx)),
                        ),
                );
        }
        if let Some(status) = self.files_panel.git_status.get(checkout_id) {
            if status.files.is_empty() {
                body = body.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_color(roles.text_muted)
                        .child("No changed files."),
                );
            } else {
                body = body.child(self.changes_list_section(status, checkout_id, roles, cx));
            }
        } else if !self.files_panel.git_status_errors.contains_key(checkout_id) {
            body = body.child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(roles.text_muted)
                    .child("Loading changes…"),
            );
        }
        body.children(self.changes_review_notes(checkout_id, roles, cx))
            .children(self.external_notices(checkout_id, roles, cx))
            .into_any_element()
    }

    fn entry_row_element(
        &self,
        prepared: &PreparedTree<'_>,
        row: (&muster_core::files::FileEntry, usize, f32),
        selected_path: Option<&str>,
        owner: Rc<(Repo, Checkout)>,
        weak: gpui_kit::WeakEntity<TerminalWindow>,
        roles: Roles,
    ) -> AnyElement {
        let (entry, depth, natural_width) = row;
        let checkout = &owner.1;
        let path = entry.path.clone();
        let menu = path_menu(&checkout.id, &path, true, &weak);
        let directory = entry.directory;
        let key = (checkout.id.clone(), path.clone());
        let open = self.files_panel.expanded_files.contains(&key);
        let empty = directory && listed_directory_is_empty(&self.files_panel.file_entries, &key);
        let status = status_of(prepared.statuses, &path);
        let marker = status.marker;
        let selected = selected_path == Some(path.as_str());
        // A dotfile is quieted rather than recoloured: a colour of
        // its own would win over the one the row hands down.
        let quiet = entry.name.starts_with('.');
        row_chrome(
            div()
                .id(format!("file-row-{path}"))
                .group(format!("file-row-{path}"))
                .flex()
                .items_center()
                .relative()
                .min_w(px(natural_width))
                .h(px(ROW_HEIGHT))
                .gap(px(prepared.gap))
                .pl(px(tree_inset(depth)))
                .pr(px(INSET))
                // The fold's slot, held at its width on a file so
                // a folder's glyph and a file's icon land on one
                // column and a name does not move under the
                // pointer.
                .child(
                    div()
                        .id(format!("file-slot-{path}"))
                        .test_support()
                        .flex_shrink_0()
                        .size(px(FOLD_SLOT))
                        .when(directory && !empty, |slot| {
                            slot.child(Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            }))
                        }),
                )
                .child(file_icons::element(
                    format!("file-icon-{path}"),
                    &entry.name,
                    directory,
                    px(ICON),
                    &roles,
                ))
                .child(
                    div()
                        .id(format!("file-name-{path}"))
                        .test_support()
                        .flex_1()
                        .whitespace_nowrap()
                        .text_color(if selected || directory {
                            roles.text
                        } else {
                            roles.text_muted
                        })
                        .group_hover(format!("file-row-{path}"), |style| {
                            style.text_color(roles.text)
                        })
                        .when(quiet, |name| name.opacity(0.72))
                        .child(entry.name.clone()),
                )
                // Legacy's order: the fold, the icon, the name,
                // then what Git did to it and what that cost.
                .when(!marker.is_empty(), |row| {
                    row.child(status_chip(&path, marker, roles))
                })
                .when(
                    status.additions.is_some() || status.deletions.is_some(),
                    |row| row.child(count_chips(&path, status, roles)),
                )
                .child(row_control(
                    format!("file-control:{path}"),
                    path.clone(),
                    Some(path.clone()),
                    selected,
                    (directory && !empty).then_some(open),
                    move |event, window, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            let (repo, checkout) = owner.as_ref();
                            if app.navigation.active_checkout.as_ref() != Some(&checkout.id) {
                                return;
                            }
                            if directory {
                                if empty {
                                    return;
                                }
                                let key = (checkout.id.clone(), path.clone());
                                if !app.files_panel.expanded_files.remove(&key) {
                                    app.files_panel.expanded_files.insert(key.clone());
                                    if !app.files_panel.file_entries.contains_key(&key)
                                        && !app.files_panel.file_loading.contains(&key)
                                    {
                                        app.request_directory(
                                            repo.clone(),
                                            checkout.clone(),
                                            path.clone(),
                                            window,
                                            cx,
                                        );
                                    }
                                } else {
                                    app.forget_subtree(&key);
                                }
                            } else {
                                app.request_document_with(
                                    repo.clone(),
                                    checkout.clone(),
                                    path.clone(),
                                    ViewOpen::from_click(event),
                                    window,
                                    cx,
                                );
                            }
                            cx.notify();
                        });
                    },
                )),
            roles,
            selected,
        )
        .context_menu(menu)
        .into_any_element()
    }

    fn tree_row_element(
        &self,
        prepared: &PreparedTree<'_>,
        index: usize,
        selected: Option<&str>,
        owner: &Rc<(Repo, Checkout)>,
        weak: gpui_kit::WeakEntity<TerminalWindow>,
        roles: Roles,
    ) -> AnyElement {
        match &prepared.rows[index] {
            TreeRow::Note {
                path,
                message,
                depth,
                ..
            } => note_row(
                path,
                message,
                *depth,
                px(prepared.widest),
                owner.clone(),
                weak,
                roles,
            ),
            TreeRow::Entry { entry, depth, .. } => self.entry_row_element(
                prepared,
                (entry, *depth, prepared.row_widths[index]),
                selected,
                owner.clone(),
                weak,
                roles,
            ),
        }
    }

    fn files_tree_list(
        &self,
        prepared: &PreparedTree<'_>,
        viewport_height: gpui_kit::Pixels,
        owner: &Rc<(Repo, Checkout)>,
        weak: gpui_kit::WeakEntity<TerminalWindow>,
        scroll: &gpui_kit::ScrollHandle,
        roles: Roles,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        // The scroll bounds still describe the previous frame on resize.
        // The current viewport bounds the tree even before its first layout.
        let (drawn, above, below) =
            tree_window(prepared.rows.len(), tree_top_row(scroll), viewport_height);
        let selected = self
            .files_panel
            .selected_file
            .get(&owner.1.id)
            .map(String::as_str);
        div()
            .id("files-tree")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_scroll()
            .track_scroll(scroll)
            // Even when the widest row is off screen the list must retain
            // its entire horizontal extent. Only the spacer needs that width.
            .child(div().flex_none().w(px(prepared.widest)).h(px(above)))
            .children(drawn.map(|index| {
                self.tree_row_element(prepared, index, selected, owner, weak.clone(), roles)
            }))
            .child(div().flex_none().h(px(below)))
    }

    fn files_tree_section(
        &self,
        list: gpui_kit::Stateful<gpui_kit::Div>,
        stacked: &[Ancestor],
        checkout_id: &str,
        prepared: &PreparedTree<'_>,
        weak: gpui_kit::WeakEntity<TerminalWindow>,
        roles: Roles,
    ) -> gpui_kit::Div {
        let stacked_for = stacked
            .iter()
            .map(|ancestor| {
                sticky_row(
                    ancestor,
                    checkout_id,
                    px(prepared.widest),
                    prepared.gap,
                    weak.clone(),
                    roles,
                )
            })
            .collect::<Vec<_>>();
        let has_stack = !stacked.is_empty();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .py(px(4.))
            .child(list.flex_1().min_h_0().w_full())
            .when(has_stack, |tree| {
                tree.child(
                    div()
                        .id("file-stack")
                        .test_support()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .bg(roles.surface)
                        .children(stacked_for),
                )
            })
    }

    fn root_state_children(
        &self,
        root: &(String, String),
        repo: &Repo,
        checkout: &Checkout,
        checkout_id: &str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut children = Vec::new();
        // The root's own state is drawn below the tree rather than in it: there is
        // no directory row for a note to sit under. Everything a folder below the
        // root has to say about itself is a row inside the list, where it can be
        // scrolled to and cannot resize the list around it.
        if let Some(error) = self.files_panel.file_errors.get(root) {
            children.push(
                div()
                    .px_3()
                    .py_1()
                    .text_color(roles.status.warning)
                    .child(format!("Could not list the checkout root: {error}"))
                    .into_any_element(),
            );
            let rrepo = repo.clone();
            let rcheckout = checkout.clone();
            children.push(
                Button::new("retry-list-root")
                    .ghost()
                    .small()
                    .label("Retry")
                    .accessibility_label("Retry listing the checkout root")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.request_directory(
                            rrepo.clone(),
                            rcheckout.clone(),
                            String::new(),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
        if self.files_panel.file_loading.contains(root) {
            children.push(
                div()
                    .px_3()
                    .py_1()
                    .text_color(roles.text_muted)
                    .child("Loading files…")
                    .into_any_element(),
            );
        }
        if self
            .files_panel
            .file_entries
            .get(root)
            .is_some_and(Vec::is_empty)
            && !self.files_panel.file_loading.contains(root)
            && !self.files_panel.file_errors.contains_key(root)
        {
            children.push(div().px_3().child("No files").into_any_element());
        }
        children.extend(self.external_notices(checkout_id, roles, cx));
        children
    }

    fn external_notices(
        &self,
        checkout_id: &str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut children = Vec::new();
        for ((notice_checkout, path), error) in &self.files_panel.external_notices {
            if notice_checkout.as_str() != checkout_id {
                continue;
            }
            let message = error.clone();
            let dismiss = (notice_checkout.clone(), path.clone());
            children.push(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_color(roles.status.warning)
                    .child(div().min_w_0().truncate().child(message))
                    .child(
                        Button::new(format!("dismiss-external-{path}"))
                            .text()
                            .cursor_default()
                            .small()
                            .label("Dismiss")
                            .accessibility_label("Dismiss the message about this file")
                            .on_click(cx.listener(move |app, _, _, _| {
                                app.files_panel.external_notices.remove(&dismiss);
                            })),
                    )
                    .into_any_element(),
            );
        }
        children
    }

    pub(crate) fn files_inspector(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let roles = Roles::of(cx);
        let id = self.navigation.active_checkout.as_deref()?;
        let (repo, checkout) = self.navigation.checkout_snapshot(id)?;
        if checkout.is_missing || self.navigation.archived.contains(id) {
            return None;
        }
        let checkout_id = id.to_owned();
        // The group rescales its slots when the window resizes. A panel that
        // kept the remembered width would leave the rest of the slot unpainted.
        let mut panel = div()
            .id("inspector-panel")
            .test_support()
            .track_focus(&self.frame.files_panel_focus)
            .w_full()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(self.frame.material.panel(&roles))
            .text_size(px(ROW_TEXT_PX));
        // The panel's own edge is drawn only where the panel is beside the
        // body: under the sidebar the divider between them is the group's
        // own handle, and a border here would draw a second line beside it.
        let layout = self.navigation.panel_layout;
        if layout == PanelLayout::Side {
            panel = panel.border_l_1().border_color(roles.border);
        }
        let files_tab =
            self.files_panel.inspector_tab == InspectorTab::Files || repo.kind != RepoKind::Git;
        panel = panel.child(self.files_tabs(&checkout_id, &repo, files_tab, layout, roles, cx));
        if !files_tab {
            return Some(
                panel
                    .child(self.changes_body(&checkout_id, &repo, roles, cx))
                    .into_any_element(),
            );
        }

        if !self
            .files_panel
            .file_entries
            .contains_key(&(checkout_id.clone(), String::new()))
            && !self
                .files_panel
                .file_loading
                .contains(&(checkout_id.clone(), String::new()))
            && !self
                .files_panel
                .file_errors
                .contains_key(&(checkout_id.clone(), String::new()))
        {
            self.request_directory(repo.clone(), checkout.clone(), String::new(), window, cx);
        }
        if repo.kind == RepoKind::Git
            && !self.files_panel.git_status.contains_key(&checkout_id)
            && !self
                .files_panel
                .git_status_errors
                .contains_key(&checkout_id)
            && !self.files_panel.git_status_running.contains(&checkout_id)
        {
            self.request_git_status(&checkout_id, cx);
        }
        let panel_width = self.inspector_width(cx);
        let prepared = prepare_tree(
            &TreeSource {
                checkout: &checkout_id,
                entries: &self.files_panel.file_entries,
                loading: &self.files_panel.file_loading,
                errors: &self.files_panel.file_errors,
                expanded: &self.files_panel.expanded_files,
                statuses: self.files_panel.status_index.get(&checkout_id),
            },
            &mut self.files_panel.measured_widths,
            window,
            panel_width,
        );
        let weak = cx.weak_entity();
        let scroll = self.frame.files_scroll.clone();
        // Before this frame's layout, the offset and bounds describe the previous
        // frame. Use that observation for the row window and sticky stack rather
        // than laying out the tree twice.
        let top_row = tree_top_row(&scroll);
        // The stack is laid inside the tree's box and clipped by it, so what it may cover
        // is that box's height: the window's is taller, and a stack sized to it hides
        // more of the tree than it has room for.
        let stacked = if self.files_panel.tree_sticky_scroll {
            sticky_ancestors(
                &prepared.rows,
                top_row,
                stack_room(scroll.bounds().size.height),
            )
        } else {
            Vec::new()
        };
        // One shared checkout snapshot per render, not a clone per file.
        let owner = Rc::new((repo, checkout));
        let list = self.files_tree_list(
            &prepared,
            window.viewport_size().height,
            &owner,
            weak.clone(),
            &scroll,
            roles,
        );
        let root = (checkout_id.clone(), String::new());
        let mut body = div().flex_1().min_h_0().flex().flex_col();
        // The stack is drawn over the rows it names rather than above them, which is
        // what Legacy's negative margin buys in CSS and what a second child of the same
        // box buys here: the tree's geometry does not move when the stack appears.
        body = body.child(self.files_tree_section(
            list,
            &stacked,
            &checkout_id,
            &prepared,
            weak,
            roles,
        ));
        body = body.children(self.root_state_children(
            &root,
            &owner.0,
            &owner.1,
            &checkout_id,
            roles,
            cx,
        ));
        Some(panel.child(body).into_any_element())
    }
}

/// The queue is arithmetic, so it is checked without a window.
///
/// The three properties are the ones that keep a workspace from forking Git
/// once per changed file: the number running is the limit whatever is queued
/// behind it, a read nobody wants any more is dropped instead of run, and a
/// read that has started keeps its slot until it has actually finished, so a
/// stale answer still costs what a wanted one costs.
#[cfg(test)]
mod tests {
    use super::*;

    /// Closing a directory forgets its subtree and nothing else. The separator is the whole
    /// test: `src-tauri` shares a prefix with `src` and has nothing to do with it.
    #[test]
    fn within_spans_a_directory_and_its_descendants_only() {
        assert!(within("outer", "outer"));
        assert!(within("outer/inner", "outer"));
        assert!(within("outer/inner/deep.txt", "outer"));
        assert!(!within("src-tauri", "src"));
        assert!(!within("outermost", "outer"));
        assert!(!within("", "outer"));
        assert!(within("outer", ""));
    }

    #[test]
    fn a_folder_is_empty_only_after_an_empty_listing_arrives() {
        let empty = ("checkout".into(), "empty".into());
        let populated = ("checkout".into(), "populated".into());
        let entries = HashMap::from([
            (empty.clone(), Vec::new()),
            (
                populated.clone(),
                vec![muster_core::files::FileEntry {
                    name: "file".into(),
                    path: "populated/file".into(),
                    directory: false,
                }],
            ),
        ]);
        assert!(listed_directory_is_empty(&entries, &empty));
        assert!(!listed_directory_is_empty(&entries, &populated));
        assert!(!listed_directory_is_empty(
            &entries,
            &("checkout".into(), "unread".into())
        ));
    }

    fn changed_file(path: &str) -> muster_core::navigation::ChangedFile {
        muster_core::navigation::ChangedFile {
            path: path.to_owned(),
            old_path: None,
            status: "M".into(),
            additions: None,
            deletions: None,
        }
    }

    #[test]
    fn change_rows_keep_git_order_and_disambiguate_repeated_names() {
        let files = [
            "lib.rs",
            "crates/東京/app/src/main.rs",
            "crates/東京/app/src/unique.rs",
            "crates/東京/core/src/main.rs",
            "crates/東京/core/src/lib.rs",
            "README.md",
        ]
        .map(changed_file);
        let rows = change_rows(&files, false);
        let labels: Vec<_> = rows
            .iter()
            .map(|row| match *row {
                ChangeRow::Directory(index) => (change_path(&files[index].path).0, None),
                ChangeRow::File { index, context } => {
                    let (directory, name) = change_path(&files[index].path);
                    (name, context.map(|start| &directory[start..]))
                }
            })
            .collect();
        assert_eq!(
            labels,
            [
                ("/", None),
                ("lib.rs", Some("/")),
                ("crates/東京/app/src", None),
                ("main.rs", Some("app/src")),
                ("unique.rs", None),
                ("crates/東京/core/src", None),
                ("main.rs", Some("core/src")),
                ("lib.rs", Some("crates/東京/core/src")),
                ("/", None),
                ("README.md", None),
            ]
        );
    }

    #[test]
    fn short_changes_lists_keep_each_path_in_git_order_without_heading_rows() {
        let files = ["src/a.rs", "a.rs", "tests/a.rs", "b.rs"].map(changed_file);
        let rows = change_rows(&files, true);
        assert_eq!(rows.len(), files.len());
        for (expected, row) in rows.into_iter().enumerate() {
            let ChangeRow::File { index, context } = row else {
                panic!("heading instead of file")
            };
            assert_eq!(index, expected);
            let directory = change_path(&files[index].path).0;
            assert_eq!(context.map(|start| &directory[start..]), Some(directory));
        }
    }

    #[test]
    fn change_labels_keep_renames_exact_counts_and_unknowns() {
        let mut file = changed_file("src/new.rs");
        file.old_path = Some("src/old.rs".into());
        assert_eq!(change_label(&file), "src/old.rs → src/new.rs");
        file.additions = Some(u64::MAX);
        file.deletions = Some(0);
        assert_eq!(
            change_label(&file),
            "src/old.rs → src/new.rs  +18446744073709551615  −0"
        );
    }

    #[test]
    fn tree_labels_use_the_latest_status_and_skip_zero_and_unknown_counts() {
        use muster_core::navigation::{DiffOrigin, GitStatus};
        let mut status = GitStatus {
            branch: None,
            head: None,
            default_branch: "main".into(),
            requested_origin: DiffOrigin::WorkingTree,
            origin: DiffOrigin::WorkingTree,
            ahead_count: None,
            files: vec![changed_file("lib.rs")],
        };
        status.files[0].additions = Some(u64::MAX);
        status.files[0].deletions = Some(0);
        let first = status_index(&status);
        let row = status_of(Some(&first), "lib.rs");
        assert_eq!(row.additions.as_deref(), Some("+18446744073709551615"));
        assert!(row.deletions.is_none());
        status.files[0].additions = None;
        status.files[0].deletions = Some(12);
        let refreshed = status_index(&status);
        let row = status_of(Some(&refreshed), "lib.rs");
        assert!(row.additions.is_none());
        assert_eq!(row.deletions.as_deref(), Some("−12"));
        assert!(status_of(Some(&refreshed), "absent").deletions.is_none());
    }

    #[test]
    fn files_show_filtered_markers_from_both_porcelain_columns() {
        for (status, marker) in [
            (" M", "M"),
            ("MM", "M"),
            ("AM", "A"),
            (" D", "D"),
            ("UU", "U"),
            ("AA", "U"),
            ("??", ""),
            ("R ", ""),
        ] {
            assert_eq!(file_marker(status), marker);
        }
    }

    #[test]
    fn a_diff_queue_runs_so_many_reads_and_drops_the_rest() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repo::plain(directory.path(), "queue").unwrap();
        let checkout = repo.checkouts[0].clone();
        let work = |index: usize| DiffWork {
            key: ("checkout".to_owned(), format!("file-{index}")),
            token: index as u64,
            path: format!("file-{index}"),
            repo: repo.clone(),
            checkout: checkout.clone(),
            origin: muster_core::navigation::DiffOrigin::DefaultBranch,
            status_diff: None,
        };
        let mut queue = DiffQueue::default();
        let mut wanted = HashMap::new();
        let offered = DIFF_CONCURRENCY + 3;
        for index in 0..offered {
            let work = work(index);
            wanted.insert(work.key.clone(), work.token);
            assert!(queue.want(work), "a queue with room refused a read");
        }
        for _ in 0..DIFF_CONCURRENCY {
            assert!(queue.take(&wanted).is_some());
        }
        assert_eq!(queue.running(), DIFF_CONCURRENCY);
        assert!(
            queue.take(&wanted).is_none(),
            "the queue started more reads than the limit"
        );
        assert_eq!(queue.waiting(), offered - DIFF_CONCURRENCY);
        // A read invalidated while it waited gives its room back and drops out,
        // and the wanted read behind it runs in its place.
        let stale = work(DIFF_CONCURRENCY).key.clone();
        wanted.remove(&stale);
        for _ in 0..DIFF_CONCURRENCY {
            queue.finished();
        }
        let next = queue
            .take(&wanted)
            .expect("a wanted read behind a stale one");
        assert_ne!(next.key, stale);
        assert_eq!(queue.running(), 1);
        assert_eq!(queue.waiting(), offered - DIFF_CONCURRENCY - 2);
        // Stopping wanting a path takes it out of the queue, and nothing else:
        // the read already running keeps its slot until it finishes.
        let dropped = work(501).key.clone();
        for read in [work(500), work(501)] {
            wanted.insert(read.key.clone(), read.token);
            assert!(queue.want(read));
        }
        let before = queue.waiting();
        queue.forget(&dropped);
        assert_eq!(queue.waiting(), before - 1);
        assert_eq!(queue.running(), 1);
        // A refresh of a path whose read is still running is another entry, not
        // another slot: the running read still counts, and topping the queue up
        // past that still does not start more than the limit.
        let refreshed = DiffWork {
            key: next.key.clone(),
            token: wanted[&next.key] + 100,
            ..work(0)
        };
        wanted.insert(next.key.clone(), refreshed.token);
        assert!(queue.want(refreshed));
        while queue.running() < DIFF_CONCURRENCY {
            assert!(queue.take(&wanted).is_some());
            let filler = work(600 + queue.running());
            wanted.insert(filler.key.clone(), filler.token);
            assert!(queue.want(filler));
        }
        assert!(
            queue.take(&wanted).is_none(),
            "a same-path refresh started more reads than the limit"
        );
        assert_eq!(queue.running(), DIFF_CONCURRENCY);
        for _ in 0..DIFF_CONCURRENCY {
            queue.finished();
        }
        // Every wanted read runs once the slots come back, and the queue does
        // not keep anything the window has moved on from.
        while queue.take(&wanted).is_some() {}
        assert_eq!(queue.waiting(), 0);
        // A pump with nothing left to hand out spends nothing: a slot is only
        // ever held by a read that exists.
        let settled = queue.running();
        assert!(queue.take(&wanted).is_none());
        assert_eq!(queue.running(), settled);
        let mut full = DiffQueue::default();
        for index in 0..DIFF_QUEUE_LIMIT {
            assert!(full.want(work(index)));
        }
        assert!(
            !full.want(work(DIFF_QUEUE_LIMIT)),
            "the queue grew past its limit"
        );
        assert_eq!(full.waiting(), DIFF_QUEUE_LIMIT);
    }
}
