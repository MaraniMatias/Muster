//! The left panel: repositories, their worktrees, and the terminals in them.
//!
//! The sidebar is one list drawn four ways — a repository heading, a worktree
//! row, a terminal row, and the rows naming the files and change sets this window
//! has open in that workdir — and it is also the window's drag surface: a
//! terminal can be picked up and dropped into another worktree, and the drop slot
//! has to appear where the row would have been, not where the row happens to be.
//!
//! So the drag is not a decoration on top of the list. Both halves live here:
//! the rows, and the geometry the gesture is resolved against.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Button as BaseButton;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    input::Input,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement,
    spinner::Spinner,
    Disableable, Icon, Sizable,
};
use gpui_kit::{
    canvas, div, prelude::FluentBuilder, px, AnyElement, App, Bounds, Context, Hsla,
    InteractiveElement, IntoElement, Length, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt, Window,
};
use muster_core::workspace::{Checkout, Repo, RepoKind, Session};

use crate::app::{
    baseline_from_bottom, sidebar_faint_ink, sidebar_name, sidebar_repo_path, sidebar_row_focus,
    sidebar_text_width, toggle, ButtonA11y, TerminalWindow, ViewKind, ViewOpen, ViewPin,
    UI_FONT_FAMILY,
};
use crate::file_icons;
use crate::inspector::{panel_action, panel_header, panel_header_row};
use crate::navigation::{checkout_title, session_title, DropEdge, ForegroundProgram, Navigation};
use crate::terminal::{PiTaskState, ShellState};
use crate::theme::{
    compact::{CONTROL_RADIUS, ICON, INSET, ROW_HEIGHT, ROW_TEXT_PX},
    Roles,
};
use crate::tooltip::RestingTooltip;

pub(crate) const SIDEBAR_DRAG_THRESHOLD: f32 = 5.0;
pub(crate) const SIDEBAR_SCROLL_EDGE: f32 = 36.0;

#[cfg(test)]
thread_local! {
    pub(crate) static SESSION_PRESENTATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Never clip a shortcut or take space from the action it describes.
pub(crate) fn shortcut_hint(
    window: &Window,
    id: &'static str,
    shortcut: &'static str,
    room: f32,
    ink: Hsla,
) -> Option<AnyElement> {
    const SIZE: f32 = 11.;
    if room <= 0. || sidebar_text_width(window, shortcut, SIZE) > px(room) {
        return None;
    }
    Some(
        div()
            .id(id)
            .test_support()
            .whitespace_nowrap()
            .text_size(px(SIZE))
            .text_color(ink)
            .child(shortcut)
            .into_any_element(),
    )
}

/// The sizes the repository heading's name and path are drawn at.
///
/// The two are one line of text, so their baselines have to meet: the sizes
/// are named here because the baseline of the pair is computed from them.
pub(crate) const HEADING_NAME_SIZE: f32 = ROW_TEXT_PX;
pub(crate) const HEADING_PATH_SIZE: f32 = 11.;
const REPO_HEADING_HEIGHT: f32 = 30.;
const ROW_GAP: f32 = 6.;
const DISCLOSURE: f32 = 14.;
const BRANCH_STEP: f32 = 14.;
const SESSION_INSET: f32 = 11.;
const GUIDE_LEFT: f32 = INSET + BRANCH_STEP + DISCLOSURE + ROW_GAP + ICON / 2.;
const CHILD_ICON: f32 = GUIDE_LEFT + 1. + SESSION_INSET;
const CHILD_TEXT: f32 = CHILD_ICON + ICON + ROW_GAP;
const CLOSE_SLOT: f32 = 20.;
const STATE_TEXT: f32 = 11.;
pub(crate) const REPO_PREFIX: f32 = DISCLOSURE + ICON + 2. * ROW_GAP;

/// Session rows paint their labels separately. Use the base control for
/// the hit area, retaining Kit's pointer focus and text-selection policy.
/// A close prompt canceled with Escape must return to the prior terminal.
fn session_button(id: String) -> BaseButton {
    BaseButton::new(SharedString::from(id))
        .absolute()
        .cursor_default()
        .rounded(px(CONTROL_RADIUS))
        .on_any_mouse_down(|event, window, cx| {
            window.prevent_default();
            if event.button == MouseButton::Left {
                gpui_kit::component::GlobalState::suppress_text_selection(cx);
            }
        })
}

// The scroll owner resolves the clip and clamps its offset in prepaint.
// Use those bounds even on a first frame, resize or full-page jump.
fn session_layer(
    width: Length,
    height: Pixels,
    render: impl FnOnce(bool, &mut Window, &mut App) -> Option<AnyElement> + 'static,
) -> AnyElement {
    canvas(
        move |bounds, window, cx| {
            let visible = bounds.intersects(&window.content_mask().bounds);
            let mut element = render(visible, window, cx)?;
            element.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(element)
        },
        |_, element, window, cx| {
            if let Some(mut element) = element {
                element.paint(window, cx);
            }
        },
    )
    .w(width)
    .h(height)
    .into_any_element()
}

/// Accessibility traversal requires real descendants for offscreen rows.
fn session_visual(
    window: &Window,
    width: Length,
    height: Pixels,
    render: impl FnOnce(&Window) -> AnyElement + 'static,
) -> AnyElement {
    if window.is_a11y_active() {
        render(window)
    } else {
        session_layer(width, height, move |visible, window, _| {
            visible.then(|| render(window))
        })
    }
}

pub(crate) fn foreground_program_icon(
    program: ForegroundProgram,
    size: Pixels,
    color: Hsla,
) -> AnyElement {
    match program {
        ForegroundProgram::Pi => div()
            .flex()
            .flex_shrink_0()
            .size(size)
            .items_center()
            .justify_center()
            .font_family(UI_FONT_FAMILY)
            .text_size(size)
            .line_height(size)
            .text_color(color)
            .child("π")
            .into_any_element(),
    }
}

/// The glyph a terminal row wears in front of its name.
///
/// The program's own, unless a turn is running: that is the one state that
/// moves, and a static list cannot say that about itself. A session that is
/// waiting for an answer wears a question instead, because the answer is the
/// only thing the person can give it.
pub(crate) fn session_glyph(
    program: Option<ForegroundProgram>,
    working: bool,
    asking: bool,
    size: Pixels,
    color: Hsla,
) -> AnyElement {
    if working {
        return Spinner::new()
            .with_size(size)
            .color(color)
            .into_any_element();
    }
    if asking {
        return Icon::new(IconName::BadgeQuestionMark)
            .size(size)
            .text_color(color)
            .into_any_element();
    }
    program.map_or_else(
        || {
            Icon::new(IconName::SquareTerminal)
                .size(size)
                .text_color(color)
                .into_any_element()
        },
        |program| foreground_program_icon(program, size, color),
    )
}

/// Announce the state in words as well as showing it on the glyph.
pub(crate) fn session_row_label(title: &str, state_note: &str) -> String {
    format!("Terminal session: {title}, {state_note}")
}

/// A short status for verified Pi sessions. Never infer why a turn is blocked.
pub(crate) fn pi_badge(status: &crate::terminal::SessionStatus) -> Option<&'static str> {
    if status.poll_error.is_some()
        || status.shell != ShellState::Running
        || crate::navigation::foreground_program(status.foreground.app.as_deref())
            != Some(ForegroundProgram::Pi)
    {
        return None;
    }
    match status.pi_task? {
        PiTaskState::Working => Some("Working"),
        PiTaskState::Blocked => Some("Blocked"),
        PiTaskState::Done => Some("Done"),
        PiTaskState::Error => Some("Failed"),
        PiTaskState::Idle => None,
    }
}

/// Detailed task wording and motion for the Pi glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PiRowState {
    /// The words the row says beside its name.
    pub(crate) note: &'static str,
    /// Whether a turn is running, which is the one state that moves.
    pub(crate) working: bool,
    /// Whether the last turn failed.
    pub(crate) failed: bool,
}

/// What a row says about the task in front of it, given what Pi reported.
pub(crate) fn pi_row_state(task: Option<PiTaskState>) -> PiRowState {
    let note = crate::terminal::pi_task_note(task);
    match task {
        Some(PiTaskState::Working) => PiRowState {
            note,
            working: true,
            failed: false,
        },
        Some(PiTaskState::Error) => PiRowState {
            note,
            working: false,
            failed: true,
        },
        _ => PiRowState {
            note,
            working: false,
            failed: false,
        },
    }
}

pub(crate) fn sidebar_scroll_step(distance: f32) -> f32 {
    distance.signum() * (distance.abs() / 2.).clamp(2., 14.)
}

/// What kind of work an item is.
///
/// The same path is two different things when it is being edited and when its
/// change is being read, so an item says which: a draft in `src/main.rs` and a
/// review of it are two rows, not two names for one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenKind {
    Document,
    Diff,
}

/// One piece of work this window is in the middle of.
///
/// Not something a person opened and not something they are looking at now: a
/// file they only read is not unfinished work, and neither is a file they are
/// editing somewhere else. `count` is what is waiting on it — a draft is one
/// thing being typed, and a review is however many notes it holds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OpenItem {
    pub(crate) checkout_id: String,
    pub(crate) kind: OpenKind,
    pub(crate) path: String,
    pub(crate) count: usize,
}

fn item_path(window: &Window, path: &str, room: f32) -> String {
    let name = sidebar_name(window, path, room);
    if sidebar_text_width(window, &name, ROW_TEXT_PX).as_f32() <= room {
        name
    } else {
        path.rsplit('/').next().unwrap_or(path).to_owned()
    }
}

impl OpenItem {
    fn marker(&self) -> String {
        match (self.kind, self.count) {
            (OpenKind::Document, _) => "(edited)".into(),
            (OpenKind::Diff, 1) => "(note)".into(),
            (OpenKind::Diff, count) => format!("({count} notes)"),
        }
    }

    // Keep the accessible label independent of the available width.
    pub(crate) fn label(&self) -> String {
        format!("{} {}", self.path, self.marker())
    }

    /// The file whose icon the row wears, from the name it resolves.
    fn file(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Whether the pane is showing this item right now.
    ///
    /// The reading still in flight counts as showing it: the document pane is
    /// on screen with its file being read, so the terminal underneath it is not
    /// what this window is looking at.
    pub(crate) fn shown_by(&self, app: &TerminalWindow) -> bool {
        let document = app
            .document_pane
            .document_target
            .as_ref()
            .map(|(checkout, path)| (checkout, path.as_str()))
            .or_else(|| {
                app.document_pane
                    .open_document
                    .as_ref()
                    .map(|(checkout, preview)| (checkout, preview.path()))
            });
        let active = app.navigation.active_checkout.as_deref() == Some(&self.checkout_id);
        match self.kind {
            OpenKind::Document => {
                active
                    && document.is_some_and(|(checkout, path)| {
                        checkout == &self.checkout_id && path == self.path
                    })
            }
            OpenKind::Diff => {
                active
                    && app.diff_pane.note_target.is_some()
                    && app
                        .diff_pane
                        .open_diff
                        .as_ref()
                        .is_some_and(|(checkout, path)| {
                            checkout == &self.checkout_id && path.as_deref() == Some(&self.path)
                        })
            }
        }
    }
}

impl TerminalWindow {
    /// Unsaved text belongs in its document slot. Notes group by path at the end.
    fn edited_items(&self, checkout: &str) -> Vec<OpenItem> {
        let mut items = Vec::new();
        if self
            .document_pane
            .document_view
            .as_ref()
            .is_some_and(|view| view.is_dirty() || view.durability_uncertain)
            && let Some((_, path)) = self
                .document_pane
                .document_target
                .as_ref()
                .map(|(id, path)| (id, path.as_str()))
                .or_else(|| {
                    self.document_pane
                        .open_document
                        .as_ref()
                        .map(|(id, preview)| (id, preview.path()))
                })
                .filter(|(id, _)| id.as_str() == checkout)
        {
            items.push(OpenItem {
                checkout_id: checkout.to_owned(),
                kind: OpenKind::Document,
                path: path.to_owned(),
                count: 1,
            });
        }
        items.extend(
            self.document_pane
                .drafts
                .keys()
                .filter(|(id, _)| id == checkout)
                .map(|(id, path)| OpenItem {
                    checkout_id: id.clone(),
                    kind: OpenKind::Document,
                    path: path.clone(),
                    count: 1,
                }),
        );
        items
    }

    pub(crate) fn items_in(&self, checkout: &str) -> Vec<OpenItem> {
        let mut items = self.edited_items(checkout);
        items.extend(
            self.review
                .noted_paths(checkout)
                .into_iter()
                .map(|(path, count)| OpenItem {
                    checkout_id: checkout.to_owned(),
                    kind: OpenKind::Diff,
                    path: path.to_owned(),
                    count,
                }),
        );
        items
    }

    /// Use the same navigation path as the tree, including in-flight writes.
    pub(crate) fn request_open_item(
        &mut self,
        item: OpenItem,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if item.kind == OpenKind::Document && item.shown_by(self) {
            return;
        }
        self.open_item_now(item, window, cx);
    }

    /// Register only after the preceding document's save decision succeeds.
    pub(crate) fn register_view(&mut self, pin: ViewPin, mode: ViewOpen) {
        match mode {
            ViewOpen::Keep => self.navigation.pin_view(pin),
            ViewOpen::Preview => {
                if let Some(previous) = self.navigation.preview_view(pin) {
                    self.forget_view(&previous);
                }
            }
        }
    }

    /// Open the view the row names.
    ///
    /// The row is the way back to a file that was open, so a click on it is
    /// the same gesture that opened it the first time. A view the pane is
    /// already showing is left alone: there is nowhere to go.
    pub(crate) fn open_pinned_view(
        &mut self,
        pin: &ViewPin,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if self.shows_view(pin) {
            if pin.kind == ViewKind::Diff && self.diff_pane.note_target.take().is_some() {
                self.diff_pane.pending_note = None;
                cx.notify();
            }
            return;
        }
        let mode = if self.navigation.is_preview(pin) {
            ViewOpen::Preview
        } else {
            ViewOpen::Keep
        };
        match pin.kind {
            ViewKind::Preview => {
                let Some(path) = pin.path.clone() else {
                    return;
                };
                let Some((repo, checkout)) = self.document_source(&pin.checkout_id) else {
                    return;
                };
                self.request_document_with(repo, checkout, path, mode, window, cx);
            }
            ViewKind::Diff => {
                self.request_diff_destination(
                    &pin.checkout_id,
                    pin.path.clone(),
                    None,
                    mode,
                    window,
                    cx,
                );
            }
        }
    }

    pub(crate) fn forget_view(&mut self, pin: &ViewPin) {
        self.navigation.views.retain(|slot| slot.pin != *pin);
        match pin.kind {
            ViewKind::Preview => self.document_pane.parked.retain(|((id, path), _)| {
                id != &pin.checkout_id || Some(path) != pin.path.as_ref()
            }),
            ViewKind::Diff => self.diff_pane.forget_diff(pin),
        }
    }

    /// Closing a background document decides only that file.
    pub(crate) fn close_pinned_view(
        &mut self,
        pin: ViewPin,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if pin.kind == ViewKind::Preview {
            if let Some(path) = pin.path {
                self.request_file_close((pin.checkout_id, path), window, cx);
            }
            return;
        }
        if self.shows_view(&pin) {
            self.close_diff();
            self.focus_terminal(window, cx);
        } else {
            self.forget_view(&pin);
        }
        cx.notify();
    }

    fn open_item_now(
        &mut self,
        item: OpenItem,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((repo, checkout)) = self.document_source(&item.checkout_id) else {
            return;
        };
        match item.kind {
            OpenKind::Document => self.request_document(repo, checkout, item.path, window, cx),
            OpenKind::Diff => {
                // A grouped path resumes the last selected or saved note if
                // it still belongs here, otherwise the first included note.
                let Some(id) = self
                    .review
                    .included_notes(&item.checkout_id)
                    .filter(|note| note.path == item.path)
                    .max_by_key(|note| {
                        (
                            self.review.marked.as_ref() == Some(&note.id),
                            std::cmp::Reverse(note.line_start),
                        )
                    })
                    .map(|note| note.id.clone())
                else {
                    return;
                };
                self.request_note(&item.checkout_id, &id, window, cx);
            }
        }
    }
}

/// What the panel's drag is carrying.
///
/// One gesture and two things: a terminal that can be dropped into another
/// workdir, and a workdir that can be moved up or down the panel.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SidebarDragKind {
    Terminal {
        session_id: String,
        source_checkout: String,
    },
    Workdir {
        repo_id: String,
    },
}

pub(crate) struct SidebarDrag {
    pub(crate) kind: SidebarDragKind,
    pub(crate) origin: (f32, f32),
    pub(crate) position: (f32, f32),
    pub(crate) started: bool,
    pub(crate) target: Option<SidebarDropTarget>,
}

/// Render-only state shared by the rows of one panel. A pointer press
/// identifies the draggable item before it crosses the drag threshold.
#[derive(Clone, Copy)]
struct SidebarRowState {
    dragging: bool,
    dragging_terminal: bool,
    dragging_workdir: bool,
    pane_selected: bool,
}

impl SidebarDrag {
    /// Resolve the target once per checkout. The hit test counts slots
    /// without the carried session, but the drawn list still contains it.
    pub(crate) fn terminal_marker(
        &self,
        navigation: &Navigation,
        checkout: &Checkout,
        target: &SidebarDropTarget,
    ) -> Option<(usize, usize, DropEdge)> {
        if !self.started {
            return None;
        }
        let SidebarDragKind::Terminal {
            session_id,
            source_checkout,
        } = &self.kind
        else {
            return None;
        };
        let SidebarDropTarget::Terminal {
            checkout_id,
            index,
            edge,
        } = target
        else {
            return None;
        };
        if checkout_id != &checkout.id || (*edge == DropEdge::AfterPrevious && *index == 0) {
            return None;
        }
        let mut row = *index;
        if source_checkout == checkout_id {
            let source = checkout
                .sessions
                .iter()
                .position(|session| session.id == *session_id)?;
            if source == *index && !navigation.drop_crosses_rows(checkout_id, source, *edge) {
                return None;
            }
            if source < *index || (source == *index && *edge == DropEdge::BeforeNext) {
                row = index.checked_add(1)?;
            }
        }
        (row <= checkout.sessions.len()).then_some((row, *index, *edge))
    }

    /// Whether the drag is carrying this terminal.
    pub(crate) fn carries_terminal(&self, id: &str) -> bool {
        matches!(&self.kind, SidebarDragKind::Terminal { session_id, .. } if session_id == id)
    }

    /// Whether the drag is carrying a terminal at all.
    pub(crate) fn is_terminal(&self) -> bool {
        matches!(self.kind, SidebarDragKind::Terminal { .. })
    }
}

/// Where a drop lands.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SidebarDropTarget {
    /// A terminal slot inside a workdir.
    Terminal {
        checkout_id: String,
        index: usize,
        edge: DropEdge,
    },
    /// The boundary a workdir lands on: the number of workdirs that stay
    /// above it, counted in the panel's order as it is drawn.
    Workdir { boundary: usize },
}

#[derive(Clone)]
pub(crate) enum SidebarDropRegion {
    Session {
        checkout_id: String,
        index: usize,
    },
    Append {
        checkout_id: String,
        index: usize,
    },
    Insertion {
        checkout_id: String,
        index: usize,
        edge: DropEdge,
    },
    // A workdir heading: the pointer's half of it says whether the workdir
    // lands above the heading or below it.
    Workdir {
        index: usize,
    },
}

pub(crate) struct SidebarRowBounds {
    pub(crate) region: SidebarDropRegion,
    pub(crate) bounds: Bounds<Pixels>,
}

// Record laid-out, window-local bounds so insertion targets stay correct while scrolling.
pub(crate) fn sidebar_drag_geometry(
    region: SidebarDropRegion,
    rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
) -> AnyElement {
    canvas(
        move |bounds, _, _| rows.borrow_mut().push(SidebarRowBounds { region, bounds }),
        |_, _, _, _| {},
    )
    .absolute()
    .left(px(0.))
    .right(px(0.))
    .top(px(0.))
    .bottom(px(0.))
    .into_any_element()
}

pub(crate) fn sidebar_drop_marker(
    cx: &App,
    checkout_id: String,
    index: usize,
    edge: DropEdge,
    rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
) -> AnyElement {
    let roles = Roles::of(cx);
    div()
        .id(SharedString::from(format!(
            "drop-slot-{checkout_id}-{index}"
        )))
        .test_support()
        .relative()
        .flex()
        .items_center()
        .h(px(ROW_HEIGHT))
        .pl(px(12.))
        .gap(px(7.))
        .border_1()
        .border_dashed()
        .border_color(roles.drag)
        .bg(roles.surface_inset)
        .text_color(roles.drag)
        .text_size(px(11.))
        .child(Icon::new(IconName::SquareTerminal).size(px(14.)))
        .child("Drop terminal here")
        .child(sidebar_drag_geometry(
            SidebarDropRegion::Insertion {
                checkout_id,
                index,
                edge,
            },
            rows,
        ))
        .into_any_element()
}

// Window events track movement past row boundaries; MouseExitEvent cancels an abandoned gesture.
pub(crate) fn sidebar_drag_dispatcher(
    register: impl FnOnce(&mut Window, &mut App) + 'static,
) -> AnyElement {
    canvas(|_, _, _| (), move |_, _, window, cx| register(window, cx))
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .top(px(0.))
        .bottom(px(0.))
        .into_any_element()
}

impl TerminalWindow {
    pub(crate) fn select_session_after_document_decision(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.interaction.closing_sessions.contains(id) && self.navigation.select_session(id) {
            self.clear_document(cx);
            self.diff_pane.open_diff = None;
            self.persist();
            self.refresh_diff_totals(cx);
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn repo_menu(
        id: String,
        view: gpui_kit::WeakEntity<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        move |menu, _, cx| {
            let Some(owner) = view.upgrade() else {
                return menu;
            };
            let app = owner.read(cx);
            let Some(repo) = app.navigation.repos.iter().find(|repo| repo.id == id) else {
                return menu.item(PopupMenuItem::new("Folder unavailable").disabled(true));
            };
            let archived = repo
                .checkouts
                .iter()
                .filter(|checkout| {
                    !checkout.is_missing && app.navigation.archived.contains(&checkout.id)
                })
                .count();
            // A missing directory has no repository to ask about, and adding a
            // worktree is the one action that has to be a click away rather than a
            // click and a dialog further.
            let can_add = repo.kind == RepoKind::Git
                && repo
                    .checkouts
                    .iter()
                    .any(|item| item.is_primary && !item.is_missing);
            let can_close = !repo
                .checkouts
                .iter()
                .any(|checkout| app.navigation.home.as_deref() == Some(&checkout.id));
            let mut menu = menu.min_w(px(224.)).max_h(px(320.));
            // A separator is a line between two groups of rows, so it is only
            // drawn between two groups that are both there.
            let mut grouped = false;
            if can_add {
                let id = id.clone();
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::new("New worktree")
                        .icon(IconName::GitBranchPlus)
                        .on_click(move |_, _window, cx| {
                            let _ = view.update_in(cx, |app, window, cx| {
                                app.open_worktree_dialog(&id, window, cx)
                            });
                        }),
                );
                grouped = true;
            }
            if can_add && archived > 0 {
                let id = id.clone();
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!("Restore archived worktrees ({archived})"))
                        .icon(IconName::ArchiveRestore)
                        .on_click(move |_, window, cx| {
                            let _ =
                                view.update(cx, |app, cx| app.restore_archived(&id, window, cx));
                        }),
                );
                grouped = true;
            }
            if can_close {
                let id = id.clone();
                let view = view.clone();
                if grouped {
                    menu = menu.separator();
                }
                menu = menu.item(
                    PopupMenuItem::new("Remove from panel")
                        .icon(IconName::FolderMinus)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |app, cx| app.remove_repo(&id, window, cx));
                        }),
                );
            }
            menu
        }
    }

    pub(crate) fn drop_terminal(
        &mut self,
        id: &str,
        target: &str,
        index: usize,
        edge: DropEdge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = |app: &Self| {
            app.navigation
                .checkout(target)?
                .sessions
                .iter()
                .position(|session| session.id == id)
        };
        let from = position(self);
        self.move_terminal(id, target, index, window, cx);
        // Cross-checkout moves initially insert before the next live session.
        if position(self) == Some(index) && (from.is_some() || edge == DropEdge::AfterPrevious) {
            self.navigation
                .move_drop_slot(target, from.unwrap_or(index), index, edge);
        }
    }

    // Re-read the source when opening a menu and again on activation.
    // A foreground process can cause a follow-worktree move in between.
    fn menu_session_index(&self, id: &str, source: &str) -> Option<(usize, usize)> {
        if self.interaction.closing
            || self.interaction.closing_sessions.contains(id)
            || self.interaction.removing_checkouts.contains(source)
            || self.navigation.archived.contains(source)
        {
            return None;
        }
        let sessions = &self.navigation.checkout(source)?.sessions;
        let index = sessions.iter().position(|session| session.id == id)?;
        Some((index, sessions.len()))
    }

    fn terminal_menu(
        id: String,
        source: String,
        view: gpui_kit::WeakEntity<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        // Do not walk and format every checkout once per visible session
        // on every frame. Only the menu being opened needs destinations.
        move |menu, _, cx| {
            let Some(owner) = view.upgrade() else {
                return menu;
            };
            let app = owner.read(cx);
            let Some((index, count)) = app.menu_session_index(&id, &source) else {
                return menu.item(PopupMenuItem::new("Terminal unavailable").disabled(true));
            };
            let rename_id = id.clone();
            let rename_source = source.clone();
            let rename_view = view.clone();
            let mut menu = menu
                .min_w(px(224.))
                .max_h(px(320.))
                .scrollable(true)
                .item(
                    PopupMenuItem::new("Rename terminal")
                        .icon(IconName::Pencil)
                        .on_click(move |_, window, cx| {
                            let _ = rename_view.update(cx, |app, cx| {
                                if app.menu_session_index(&rename_id, &rename_source).is_some() {
                                    app.start_rename(&rename_id, window, cx);
                                }
                            });
                        }),
                )
                .separator();
            for (label, step, icon) in [
                ("Move up", -1, IconName::ChevronUp),
                ("Move down", 1, IconName::ChevronDown),
            ] {
                let id = id.clone();
                let source = source.clone();
                let view = view.clone();
                let available = index
                    .checked_add_signed(step)
                    .is_some_and(|next| next < count);
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .icon(icon)
                        .disabled(!available)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |app, cx| {
                                let Some((position, len)) = app.menu_session_index(&id, &source)
                                else {
                                    return;
                                };
                                if let Some(next) =
                                    position.checked_add_signed(step).filter(|next| *next < len)
                                {
                                    app.move_terminal(&id, &source, next, window, cx);
                                }
                            });
                        }),
                );
            }
            let mut first = true;
            for repo in &app.navigation.repos {
                for checkout in &repo.checkouts {
                    if checkout.is_missing
                        || checkout.id == source
                        || app.navigation.archived.contains(&checkout.id)
                        || app.interaction.removing_checkouts.contains(&checkout.id)
                    {
                        continue;
                    }
                    if first {
                        menu = menu.separator();
                        first = false;
                    }
                    let id = id.clone();
                    let source = source.clone();
                    let view = view.clone();
                    let target = checkout.id.clone();
                    let label =
                        format!("Move to {} / {}", repo.name, checkout_title(repo, checkout));
                    menu = menu.item(PopupMenuItem::new(label).icon(IconName::Folder).on_click(
                        move |_, window, cx| {
                            let _ = view.update(cx, |app, cx| {
                                if app.menu_session_index(&id, &source).is_some()
                                    && let Some(checkout) = app.navigation.checkout(&target)
                                {
                                    app.move_terminal(
                                        &id,
                                        &target,
                                        checkout.sessions.len(),
                                        window,
                                        cx,
                                    );
                                }
                            });
                        },
                    ));
                }
            }
            let id = id.clone();
            let source = source.clone();
            let view = view.clone();
            menu.separator().item(
                PopupMenuItem::new("Close terminal")
                    .icon(IconName::X)
                    .on_click(move |_, window, cx| {
                        let _ = view.update(cx, |app, cx| {
                            if app.menu_session_index(&id, &source).is_some() {
                                app.request_close_terminal(&id, window, cx);
                            }
                        });
                    }),
            )
        }
    }

    pub(crate) fn switch_sidebar_view(&mut self, open: bool) {
        if self.frame.appearance.open_items != open {
            std::mem::swap(&mut self.frame.scroll, &mut self.frame.inactive_scroll);
            std::mem::swap(
                &mut self.navigation.folded_repos,
                &mut self.frame.inactive_repos,
            );
            std::mem::swap(
                &mut self.navigation.folded_checkouts,
                &mut self.frame.inactive_checkouts,
            );
            self.frame.appearance.open_items = open;
        }
    }

    fn compact_sidebar(&self) -> bool {
        self.frame.appearance.open_items && self.frame.appearance.compact_open_items
    }

    // Count the same slots the tree draws, even under folded ancestors.
    // A pinned preview and its edited buffer share a single row.
    pub(crate) fn open_count(&self, checkout: &Checkout) -> usize {
        let id = &checkout.id;
        let live = checkout
            .sessions
            .iter()
            .filter(|session| self.terminals_state.terminals.contains_key(&session.id))
            .count();
        let edits = self.edited_items(id);
        if checkout.is_missing {
            return live + edits.len();
        }
        let pending = self
            .navigation
            .pending
            .values()
            .filter(|owner| *owner == id)
            .count();
        let views = self
            .navigation
            .views_in(id)
            .filter(|(_, pin)| {
                pin.kind != ViewKind::Preview
                    || !edits
                        .iter()
                        .any(|item| pin.path.as_ref() == Some(&item.path))
            })
            .count();
        live + pending + views + edits.len()
    }

    pub(crate) fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let roles = Roles::of(cx);
        let weak = cx.weak_entity();
        let drag = self.interaction.sidebar_drag.as_ref();
        let drag_rows = Rc::new(RefCell::new(Vec::new()));
        let drag_dispatcher = self.sidebar_drag_dispatcher_element(weak, drag_rows.clone());
        let mut rows = Vec::<AnyElement>::new();
        // The heading's name and path are one line of text, and one line of
        // text has one baseline. The two boxes are aligned at the foot, and a
        // smaller text's baseline sits nearer its own foot, so the path
        // hangs below the name by the difference of the two. This is that
        // difference, and it lifts the path back onto the name's baseline.
        let path_lift =
            baseline_from_bottom(window, HEADING_NAME_SIZE, gpui_kit::FontWeight::SEMIBOLD)
                - baseline_from_bottom(window, HEADING_PATH_SIZE, gpui_kit::FontWeight::NORMAL);
        // The boundary the carried workdir lands on: the number of workdirs
        // that stay above it, in the panel's order as it is drawn.
        let insertion = match self
            .interaction
            .sidebar_drag
            .as_ref()
            .and_then(|drag| drag.target.as_ref())
        {
            Some(SidebarDropTarget::Workdir { boundary }) => Some(*boundary),
            _ => None,
        };
        let layout = (path_lift, insertion);
        // Only one pane can own selection. Do not rebuild the active
        // checkout's review rows for every other expanded checkout.
        let view_is_shown = self.shows_pinned_view();
        let mut active_items = self
            .navigation
            .active_checkout
            .as_deref()
            .map(|id| self.items_in(id));
        let state = SidebarRowState {
            dragging: drag.is_some_and(|drag| drag.started),
            dragging_terminal: drag.is_some_and(SidebarDrag::is_terminal),
            dragging_workdir: drag.is_some_and(|drag| !drag.is_terminal()),
            pane_selected: view_is_shown
                || active_items
                    .as_ref()
                    .is_some_and(|items| items.iter().any(|item| item.shown_by(self))),
        };
        let open = self.frame.appearance.open_items;
        let compact = self.compact_sidebar();
        let mut count = 0;
        let mut visible = Vec::new();
        for (repo_index, repo) in self.navigation.repos.iter().enumerate() {
            visible.clear();
            for (index, checkout) in repo.checkouts.iter().enumerate() {
                if self.navigation.archived.contains(&checkout.id) {
                    continue;
                }
                let n = self.open_count(checkout);
                count += n;
                if !open || n > 0 {
                    visible.push((index, checkout));
                }
            }
            if open && visible.is_empty() {
                continue;
            }
            if repo.kind == RepoKind::Git && !compact {
                rows.push(self.repo_heading_row(
                    window,
                    cx,
                    (repo, repo_index, None),
                    drag_rows.clone(),
                    layout,
                    state,
                ));
                if self.navigation.folded_repos.contains(&repo.id) {
                    continue;
                }
            }
            for (position, &(checkout_index, checkout)) in visible.iter().enumerate() {
                let id = checkout.id.clone();
                let title = checkout_title(repo, checkout);
                let folded = self.workdir_folded(repo, checkout);
                let row = if repo.kind == RepoKind::Plain {
                    self.repo_heading_row(
                        window,
                        cx,
                        (repo, repo_index, Some(checkout)),
                        drag_rows.clone(),
                        layout,
                        state,
                    )
                } else {
                    let heading = self.workdir_row(
                        window,
                        cx,
                        repo,
                        (checkout, &title, None),
                        drag_rows.clone(),
                        state,
                    );
                    if compact && state.dragging_workdir {
                        div()
                            .relative()
                            .child(heading)
                            .child(sidebar_drag_geometry(
                                SidebarDropRegion::Workdir { index: repo_index },
                                drag_rows.clone(),
                            ))
                            .when(position == 0 && insertion == Some(repo_index), |row| {
                                row.child(
                                    div().absolute().top_0().w_full().h(px(2.)).bg(roles.accent),
                                )
                            })
                            .into_any_element()
                    } else {
                        heading
                    }
                };
                let marker = drag.and_then(|drag| {
                    drag.terminal_marker(&self.navigation, checkout, drag.target.as_ref()?)
                });
                let drop_marker = |row_index: usize, edge: DropEdge, cx: &App| {
                    let (_, index, _) =
                        marker.filter(|(row, _, side)| *row == row_index && *side == edge)?;
                    Some(sidebar_drop_marker(
                        cx,
                        id.clone(),
                        index,
                        edge,
                        drag_rows.clone(),
                    ))
                };
                if folded
                    || (checkout.is_missing
                        && checkout.sessions.is_empty()
                        && !self.document_pane.has_drafts_in(&id))
                {
                    rows.push(row);
                    if folded
                        && let Some(marker) =
                            drop_marker(checkout.sessions.len(), DropEdge::BeforeNext, cx)
                    {
                        rows.push(marker);
                    }
                    continue;
                }
                let mut checkout_children = Vec::<AnyElement>::new();

                let mut items = if self.navigation.active_checkout.as_ref() == Some(&id) {
                    active_items.take().unwrap_or_default()
                } else {
                    self.items_in(&id)
                };
                if open {
                    items.retain(|item| item.kind == OpenKind::Document);
                }
                let mut views = self.navigation.views_in(&id).peekable();
                let mut sessions = checkout.sessions.iter().enumerate();
                for slot in 0..=self.navigation.slot_count(&id) {
                    if !checkout.is_missing {
                        while let Some((_, pin)) = views.next_if(|(before, _)| *before <= slot) {
                            let row = if let Some(index) = items.iter().position(|item| {
                                pin.kind == ViewKind::Preview
                                    && item.kind == OpenKind::Document
                                    && Some(&item.path) == pin.path.as_ref()
                            }) {
                                self.item_row(window, cx, items.remove(index), &title)
                            } else {
                                self.view_row(window, cx, pin, &title)
                            };
                            checkout_children.push(row);
                        }
                    }
                    if self.navigation.pending_slot(&id, slot) {
                        if !checkout.is_missing {
                            checkout_children.push(Self::pending_row(cx, &id, &title));
                        }
                        continue;
                    }
                    let Some((session_index, session)) = sessions.next() else {
                        if slot < self.navigation.slot_count(&id) && !checkout.is_missing {
                            checkout_children.push(Self::pending_row(cx, &id, &title));
                        }
                        continue;
                    };
                    if !self.terminals_state.terminals.contains_key(&session.id) {
                        continue;
                    }
                    let session_row = Self::session_slot(
                        cx,
                        (repo_index, checkout_index, session_index),
                        drag_rows.clone(),
                        state,
                    );
                    if checkout.is_missing {
                        checkout_children.push(session_row);
                        continue;
                    }
                    if let Some(marker) = drop_marker(session_index, DropEdge::BeforeNext, cx) {
                        checkout_children.push(marker);
                    }
                    checkout_children.push(session_row);
                    if let Some(marker) =
                        drop_marker(session_index + 1, DropEdge::AfterPrevious, cx)
                    {
                        checkout_children.push(marker);
                    }
                }
                // Live sessions and edited buffers survive an external removal.
                // Do not offer fresh reads, diffs or new shells on a missing path.
                if checkout.is_missing {
                    for item in items
                        .into_iter()
                        .filter(|item| item.kind == OpenKind::Document)
                    {
                        checkout_children.push(self.item_row(window, cx, item, &title));
                    }
                    rows.push(self.workdir_group(cx, &checkout.id, row, checkout_children, None));
                    continue;
                }

                if let Some(marker) = drop_marker(checkout.sessions.len(), DropEdge::BeforeNext, cx)
                {
                    checkout_children.push(marker);
                }
                for item in items {
                    checkout_children.push(self.item_row(window, cx, item, &title));
                }

                let new_terminal =
                    self.new_terminal_row(cx, checkout, &title, drag_rows.clone(), state);
                rows.push(self.workdir_group(
                    cx,
                    &checkout.id,
                    row,
                    checkout_children,
                    Some(new_terminal),
                ));
            }
        }
        // The last boundary is below the last workdir, and there is no
        // heading there to draw the line on: the line is the end of the panel.
        if insertion == Some(self.navigation.repos.len()) {
            rows.push(div().h(px(2.)).w_full().bg(roles.accent).into_any_element());
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .id("sidebar-empty")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_2()
                    .text_sm()
                    .text_color(roles.text_muted)
                    .flex_col()
                    .child(if open {
                        "No open items"
                    } else {
                        "No open folders"
                    })
                    .when(open, |empty| {
                        empty.child(
                            Button::new("show-workspaces")
                                .small()
                                .label("Show workspaces")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.set_open_items(false, window, cx)
                                })),
                        )
                    })
                    .into_any_element(),
            );
        }
        let ghost = self.sidebar_drag_ghost();
        self.sidebar_panel(cx, rows, drag_dispatcher, ghost, state.dragging, count)
    }

    fn sidebar_drag_dispatcher_element(
        &self,
        weak: gpui_kit::WeakEntity<Self>,
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
    ) -> Option<AnyElement> {
        self.interaction.sidebar_drag.is_some().then(|| {
            let move_view = weak.clone();
            let move_rows = drag_rows.clone();
            let up_view = weak.clone();
            let up_rows = drag_rows.clone();
            let exit_view = weak.clone();
            let auto_scroll = self.interaction.sidebar_drag.as_ref().is_some_and(|drag| {
                if !drag.started {
                    return false;
                }
                let bounds = self.frame.scroll.bounds();
                let (x, y) = drag.position;
                x >= bounds.left().as_f32()
                    && x <= bounds.right().as_f32()
                    && y >= bounds.top().as_f32()
                    && y <= bounds.bottom().as_f32()
                    && (y < bounds.top().as_f32() + SIDEBAR_SCROLL_EDGE
                        || y > bounds.bottom().as_f32() - SIDEBAR_SCROLL_EDGE)
            });
            let scroll_view = weak.clone();
            let scroll_rows = drag_rows.clone();
            sidebar_drag_dispatcher(move |window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == gpui_kit::DispatchPhase::Capture {
                        let position = event.position;
                        let pressed_button = event.pressed_button;
                        let _ = move_view.update(cx, |app, cx| {
                            app.update_sidebar_drag(position, pressed_button, &move_rows, cx)
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == gpui_kit::DispatchPhase::Capture
                        && event.button == MouseButton::Left
                    {
                        let position = event.position;
                        let _ = up_view.update(cx, |app, cx| {
                            app.finish_sidebar_drag(position, &up_rows, window, cx)
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == gpui_kit::DispatchPhase::Capture {
                        let _ = exit_view.update(cx, |app, cx| {
                            if app.interaction.sidebar_drag.is_some() {
                                app.interaction.cancel_sidebar_drag();
                                cx.notify();
                            }
                        });
                    }
                });
                if auto_scroll {
                    window.on_next_frame(move |_, cx| {
                        let _ = scroll_view
                            .update(cx, |app, cx| app.tick_sidebar_drag(&scroll_rows, cx));
                    });
                }
            })
        })
    }

    pub(crate) fn quiet_workdir(&self, repo: &Repo) -> bool {
        repo.checkouts
            .iter()
            .all(|checkout| self.quiet_checkout(checkout))
    }

    pub(crate) fn quiet_checkout(&self, checkout: &Checkout) -> bool {
        self.navigation.active_checkout.as_ref() != Some(&checkout.id)
            && checkout.sessions.is_empty()
    }

    fn repo_heading_row(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        repo: (&Repo, usize, Option<&Checkout>),
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
        layout: (f32, Option<usize>),
        state: SidebarRowState,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let weak = cx.weak_entity();
        let (path_lift, insertion) = layout;
        let SidebarRowState {
            dragging,
            dragging_workdir,
            ..
        } = state;
        let (repo, repo_index, plain_checkout) = repo;
        let quiet = self.quiet_workdir(repo);
        let id = repo.id.clone();
        let folded = self.navigation.folded_repos.contains(&id);
        let toggle_id = id.clone();
        let drag_id = id.clone();
        let has_menu = (repo.kind == RepoKind::Git
            && repo
                .checkouts
                .iter()
                .any(|checkout| checkout.is_primary && !checkout.is_missing))
            || !repo
                .checkouts
                .iter()
                .any(|checkout| self.navigation.home.as_deref() == Some(&checkout.id));
        // The workdir the gesture is carrying: it is still on the panel
        // while it is held, and it is dimmed until it is put down.
        let carried = self.interaction.sidebar_drag.as_ref().is_some_and(|drag| {
            drag.started
                && matches!(&drag.kind, SidebarDragKind::Workdir { repo_id } if repo_id == &id)
        });
        let heading_group = SharedString::from(format!("repo-heading-{id}"));
        let heading = div()
            .id(SharedString::from(format!("heading-{id}")))
            .test_support()
            .group(heading_group.clone())
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .w_full()
            .h(px(REPO_HEADING_HEIGHT))
            .gap(px(ROW_GAP))
            .hover(|style| style.bg(roles.hover))
            .px(px(INSET))
            .when(has_menu, |header| header.pr(px(36.)))
            .when(repo_index > 0, |header| header.mt(px(INSET)))
            .when(plain_checkout.is_some(), |heading| heading.pl_0())
            // The workdir that is being carried is still on the panel, and
            // it is dimmed while it is held.
            .when(carried, |heading| heading.opacity(0.42))
            // The line is the boundary the workdir lands on, and it is the
            // top of the workdir that moves down.
            .when(insertion == Some(repo_index), |heading| {
                heading.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .top_0()
                        .h(px(2.))
                        .bg(roles.accent),
                )
            })
            .when(dragging_workdir, |heading| {
                heading.child(sidebar_drag_geometry(
                    SidebarDropRegion::Workdir { index: repo_index },
                    drag_rows.clone(),
                ))
            });
        let content = div()
            .id(SharedString::from(format!("heading-content-{id}")))
            .test_support()
            .flex_1()
            .min_w_0()
            .flex()
            .justify_start()
            // Bottom, not baseline: the flex engine is handed no
            // baseline to align, so `items_baseline` degrades to the
            // top, and a 13px name and an 11px path each sit half
            // their own leading below the line they share. The two
            // boxes are aligned at the foot here, and the path's own
            // margin is what puts its baseline on the name's.
            .items_end()
            .gap(px(8.))
            .child(
                div()
                    .id(SharedString::from(format!("repo-name-{id}")))
                    .test_support()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    // One line, always: a name that does not fit is
                    // cut with an ellipsis, never wrapped onto a
                    // second line that spills out of the row.
                    .whitespace_nowrap()
                    .text_size(px(HEADING_NAME_SIZE))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .when(quiet, |name| {
                        name.opacity(0.6)
                            .group_hover(heading_group.clone(), |style| style.opacity(1.))
                    })
                    .child(repo.name.clone()),
            )
            .child(
                div()
                    .id(SharedString::from(format!("repo-path-{id}")))
                    .test_support()
                    // Give the name its natural width before allocating the path.
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(HEADING_PATH_SIZE))
                    .text_color(roles.text_muted)
                    // Onto the name's baseline, which the foot of
                    // this box is not: the path is smaller, and a
                    // smaller text's baseline is nearer its own
                    // foot. See `path_lift`.
                    .mb(px(path_lift))
                    .when(quiet, |path| {
                        path.opacity(0.75)
                            .group_hover(heading_group.clone(), |style| style.opacity(1.))
                    })
                    .child(sidebar_repo_path(
                        window,
                        &repo.root,
                        &repo.name,
                        self.navigation.sidebar_width,
                        has_menu,
                    )),
            );
        let heading = if let Some(checkout) = plain_checkout {
            let row = self.workdir_row(
                window,
                cx,
                repo,
                (checkout, &repo.name, Some(content.into_any_element())),
                drag_rows,
                state,
            );
            heading.child(
                div()
                    .id(format!("fold-repo-{id}"))
                    .test_support()
                    .h(px(REPO_HEADING_HEIGHT))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .flex_1()
                    .min_w_0()
                    .child(row),
            )
        } else {
            heading
                .child(
                    Button::new(SharedString::from(format!("fold-repo-{id}")))
                        .text()
                        // The toolkit's text variant asks for a pointing hand,
                        // which is for links. This is a command.
                        .cursor_default()
                        .absolute()
                        .left_0()
                        .right(px(if has_menu { 36. } else { 8. }))
                        .top_0()
                        .bottom_0()
                        .p_0()
                        .when(dragging, |button| {
                            button.cursor(gpui_kit::CursorStyle::ClosedHand)
                        })
                        .aria_expanded(!folded)
                        .resting_tooltip(repo.root.clone())
                        .accessibility_label(format!(
                            "{} repository {} — {}",
                            if folded { "Expand" } else { "Collapse" },
                            repo.name,
                            repo.root
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener({
                                let drag_id = drag_id.clone();
                                move |app, event: &MouseDownEvent, _, cx| {
                                    app.begin_workdir_drag(&drag_id, event.position, cx);
                                }
                            }),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            // A row that was picked up and put down is not a
                            // row that was folded.
                            if app.interaction.suppress_sidebar_click {
                                app.interaction.suppress_sidebar_click = false;
                                return;
                            }
                            toggle(&mut app.navigation.folded_repos, &toggle_id);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id(format!("repo-disclosure-{id}"))
                        .test_support()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(20.))
                        .text_color(roles.text_muted)
                        .child(
                            Icon::new(if folded {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size(px(DISCLOSURE)),
                        ),
                )
                .child(
                    div()
                        .id(format!("repo-glyph-{id}"))
                        .test_support()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(20.))
                        .text_color(if folded { roles.text_muted } else { roles.text })
                        .when(quiet, |icon| {
                            icon.opacity(if folded { 0.75 } else { 0.6 })
                                .group_hover(heading_group.clone(), |style| style.opacity(1.))
                        })
                        .child(Icon::new(IconName::Folder).size(px(ICON))),
                )
                .child(content)
        };
        let heading = heading.when(has_menu, |heading| {
            let menu_id = id.clone();
            let menu_view = weak.clone();
            heading.child(
                div()
                    .absolute()
                    .right(px(8.))
                    .top(px((REPO_HEADING_HEIGHT - 20.) / 2.))
                    .w(px(20.))
                    .h(px(20.))
                    // The trigger stays lit while its menu is open, on the
                    // surface the button paints rather than on the
                    // button: a hover refines after the rest style and
                    // would paint the trigger's own transparent hover
                    // back over it.
                    .when(
                        self.interaction.open_repo_menu.as_deref() == Some(&id),
                        |trigger| trigger.bg(roles.hover),
                    )
                    .child(
                        Button::new(SharedString::from(format!("actions-{id}")))
                            .text()
                            .cursor_default()
                            .text_color(roles.text_muted)
                            .group_hover(heading_group, |style| style.text_color(roles.text))
                            .focus(|style| style.text_color(roles.text))
                            .h(px(20.))
                            .w(px(20.))
                            .p_0()
                            .when(dragging, |button| {
                                button.cursor(gpui_kit::CursorStyle::ClosedHand)
                            })
                            .icon(Icon::new(IconName::Ellipsis).size(px(14.)))
                            .accessibility_label(format!("Actions for {}", repo.name))
                            .dropdown_menu(Self::repo_menu(id.clone(), weak.clone()))
                            .on_open_change(move |open, _, cx| {
                                let _ = menu_view.update(cx, |app, cx| {
                                    if *open {
                                        app.interaction.open_repo_menu = Some(menu_id.clone());
                                    } else if app.interaction.open_repo_menu.as_deref()
                                        == Some(&menu_id)
                                    {
                                        app.interaction.open_repo_menu = None;
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            )
        });
        if has_menu {
            heading
                .context_menu(Self::repo_menu(id, weak.clone()))
                .into_any_element()
        } else {
            heading.into_any_element()
        }
    }

    fn checkout_line_counts(
        &self,
        (id, (added, removed)): (&str, (u64, u64)),
        files: Option<String>,
        row_group: &SharedString,
        row_focused: bool,
        has_close: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let roles = Roles::of(cx);
        div()
            .id(SharedString::from(format!("diff-{id}")))
            .when(!self.compact_sidebar(), |slot| {
                slot.on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener({
                        let id = id.to_owned();
                        move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.select_checkout_row(&id, window, cx);
                        }
                    }),
                )
            })
            .flex_none()
            .flex()
            .items_center()
            .text_size(px(11.))
            .when(has_close && row_focused, |slot| slot.mr(px(28.)))
            .when(has_close, |slot| {
                slot.group_hover(row_group.clone(), |style| style.mr(px(28.)))
            })
            // Keep addition/deletion signs visible alongside a known file
            // count: the two reads complete independently. Hover or focus
            // replaces the whole summary with exact line totals.
            .when_some(files, |slot, label| {
                slot.child(
                    div()
                        .id(format!("change-count-{id}"))
                        .test_support()
                        .text_color(roles.text_muted)
                        .overflow_hidden()
                        .when(row_focused, |mark| mark.w(px(0.)))
                        .group_hover(row_group.clone(), |style| style.w(px(0.)))
                        .whitespace_nowrap()
                        .child(format!("{label}  ")),
                )
            })
            .when(added > 0, |slot| {
                slot.child(
                    div()
                        .id(SharedString::from(format!("diff-mark-add-{id}")))
                        .test_support()
                        .text_color(roles.status.added)
                        .when(row_focused, |mark| mark.w(px(0.)))
                        .overflow_hidden()
                        .group_hover(row_group.clone(), |style| style.w(px(0.)))
                        .child("+"),
                )
            })
            .when(removed > 0, |slot| {
                slot.child(
                    div()
                        .id(SharedString::from(format!("diff-mark-del-{id}")))
                        .test_support()
                        .text_color(roles.status.removed)
                        .when(row_focused, |mark| mark.w(px(0.)))
                        .overflow_hidden()
                        .group_hover(row_group.clone(), |style| style.w(px(0.)))
                        .child("\u{2212}"),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("diff-figures-{id}")))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .overflow_hidden()
                    .w(if row_focused {
                        Length::Auto
                    } else {
                        px(0.).into()
                    })
                    .group_hover(row_group.clone(), |style| style.w(Length::Auto).ml(px(5.)))
                    .when(added > 0, |figures| {
                        figures.child(
                            div()
                                .text_color(roles.status.added)
                                .child(format!("+{added}")),
                        )
                    })
                    .when(removed > 0, |figures| {
                        figures.child(
                            div()
                                .text_color(roles.status.removed)
                                .child(format!("\u{2212}{removed}")),
                        )
                    }),
            )
    }

    fn workdir_folded(&self, repo: &Repo, checkout: &Checkout) -> bool {
        self.navigation.folded_checkouts.contains(&checkout.id)
            || (repo.kind == RepoKind::Plain && self.navigation.folded_repos.contains(&repo.id))
    }

    fn workdir_row(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        repo: &Repo,
        checkout: (&Checkout, &str, Option<AnyElement>),
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
        state: SidebarRowState,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let SidebarRowState {
            dragging,
            dragging_terminal,
            pane_selected,
            ..
        } = state;
        let (checkout, title, heading_content) = checkout;
        let plain = repo.kind == RepoKind::Plain;
        let compact = !plain && self.compact_sidebar();
        let context = compact.then(|| format!("{} / {title}", repo.name));
        let tooltip_title = context.as_deref().unwrap_or(title);
        let folded = self.workdir_folded(repo, checkout);
        let kind = if plain { "directory" } else { "worktree" };
        let indent = INSET + if plain || compact { 0. } else { BRANCH_STEP };

        let id = checkout.id.clone();
        let fold_id = id.clone();

        let active = self.navigation.active_checkout.as_deref() == Some(&id);
        let quiet = !checkout.is_missing && self.quiet_checkout(checkout);
        let selected = active && self.navigation.active_session.is_none() && !pane_selected;
        let has_close = repo.kind == RepoKind::Git
            && !checkout.is_primary
            && self.navigation.home.as_deref() != Some(&id);
        let line_slot = Self::line_slot(self.files_panel.diff_totals.get(&id));
        let figures_width = line_slot.map_or(0., |(added, removed)| {
            let text = match (added > 0, removed > 0) {
                (true, true) => format!("+{added} −{removed}"),
                (true, false) => format!("+{added}"),
                _ => format!("−{removed}"),
            };
            sidebar_text_width(window, &text, 11.).as_f32()
        });
        let available =
            self.navigation.sidebar_width - (INSET + indent + DISCLOSURE + ICON + 3. * ROW_GAP);
        let status = self
            .files_panel
            .git_status
            .get(&id)
            .filter(|_| !self.files_panel.git_status_errors.contains_key(&id));
        let files = status
            .filter(|status| active && !folded && line_slot.is_some() && !status.files.is_empty())
            .map(|status| match status.files.len() {
                1 => "1 file".to_owned(),
                count => format!("{count} files"),
            });
        let rest_width = files.as_ref().map_or(0., |s| {
            sidebar_text_width(window, s, STATE_TEXT).as_f32() + 22.
        });
        let split = compact && !checkout.is_missing;
        let close_width = if has_close { 28. } else { 0. };
        let room = available
            - if split {
                rest_width.max(figures_width).max(ROW_HEIGHT) + close_width
            } else {
                rest_width.max(figures_width + close_width)
            };
        let blocked = if folded && !checkout.is_missing {
            checkout
                .sessions
                .iter()
                .filter(|session| {
                    !self.interaction.closing_sessions.contains(&session.id)
                        && self
                            .terminals_state
                            .terminals
                            .get(&session.id)
                            .is_some_and(|live| {
                                live.checkout_id == id && live.shell.session.pi_blocked()
                            })
                })
                .count()
        } else {
            0
        };
        let summary = (blocked > 0).then(|| format!("{blocked} blocked"));
        // Keep the full warning in the tooltip / accessible label. On
        // short rows use the same question glyph as a waiting Pi child.
        let badge = summary.as_deref().and_then(|label| {
            let width = sidebar_text_width(window, label, STATE_TEXT).as_f32() + ROW_GAP;
            if room - width >= 64. {
                Some((false, label.to_owned(), width))
            } else {
                let count = blocked.to_string();
                let width =
                    sidebar_text_width(window, &count, STATE_TEXT).as_f32() + ICON + 2. * ROW_GAP;
                (room - width >= 24.).then_some((true, count, width))
            }
        });
        // Only paths get leading elision. Let the row truncate a branch once,
        // at its actual width after the status and close controls are laid out.
        let name = if checkout.branch.is_some() {
            title.to_owned()
        } else {
            sidebar_name(
                window,
                title,
                room - badge.as_ref().map_or(0., |(_, _, width)| *width),
            )
        };
        let icon = if checkout.is_missing {
            IconName::FolderX
        } else if self.navigation.home.as_deref() == Some(&id) {
            IconName::House
        } else if repo.kind == RepoKind::Plain {
            IconName::Folder
        } else if checkout.is_primary {
            IconName::FolderGit2
        } else {
            IconName::GitBranch
        };
        let row_group = SharedString::from(format!("checkout-row-{id}"));
        let (row_focus, row_focused) = sidebar_row_focus(window, cx, &id);
        let tooltip = match &summary {
            Some(label) => format!("{tooltip_title} — {} · Pi: {label}", checkout.path),
            None => format!("{tooltip_title} — {}", checkout.path),
        };
        let select = Button::new(SharedString::from(format!("select-checkout-{id}")))
            .text()
            .cursor_default()
            .absolute()
            .left(px(if split {
                0.
            } else {
                indent + DISCLOSURE + ROW_GAP
            }))
            .top(px(0.))
            .bottom(px(0.))
            .right(px(if split { 0. } else { INSET }))
            .when(split, |button| {
                let id = id.clone();
                button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.interaction.suppress_sidebar_click = false;
                        app.select_checkout_row(&id, window, cx);
                    }),
                )
            })
            .when(plain, |button| {
                let repo_id = repo.id.clone();
                button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                        app.begin_workdir_drag(&repo_id, event.position, cx);
                    }),
                )
            })
            .p_0()
            .aria_selected(selected)
            .accessibility_label(if checkout.is_missing {
                format!("Unavailable {kind} {title}")
            } else if let Some(label) = &summary {
                format!("Select {kind} {title}, Pi: {label}")
            } else {
                format!("Select {kind} {title}")
            })
            .when(!split, |button| button.resting_tooltip(tooltip.clone()))
            .disabled(checkout.is_missing)
            .when(dragging && !checkout.is_missing, |button| {
                button.cursor(gpui_kit::CursorStyle::ClosedHand)
            })
            .when(checkout.is_missing, |button| {
                button.cursor(gpui_kit::CursorStyle::OperationNotAllowed)
            })
            .on_click(cx.listener({
                let click_id = id.clone();
                move |app, event, window, cx| {
                    cx.stop_propagation();
                    // Compact pointer selection already ran on press.
                    if split && matches!(event, gpui_kit::ClickEvent::Mouse(_)) {
                        return;
                    }
                    if split || !std::mem::take(&mut app.interaction.suppress_sidebar_click) {
                        app.select_checkout_row(&click_id, window, cx);
                    }
                }
            }));
        let mut row = div()
            .id(row_group.clone())
            .track_focus(&row_focus)
            .group(row_group.clone())
            .flex()
            .items_center()
            .relative()
            .h(px(ROW_HEIGHT))
            .gap(px(ROW_GAP))
            .pl(px(indent))
            .pr(px(INSET))
            .when(
                !dragging && checkout.is_missing,
                |row| row.cursor(gpui_kit::CursorStyle::OperationNotAllowed),
            )
            // Hover refines after the rest style, so a selected row
            // answers the pointer with its own state instead of the
            // plain one and stays legible as the open row.
            .hover(|style| style.bg(roles.row_hover(selected)))
            .when(selected, |row| row.bg(roles.row_rest(true)))
            .when(split, |row| {
                let repo_id = repo.id.clone();
                row.resting_tooltip(tooltip)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                        app.begin_workdir_drag(&repo_id, event.position, cx);
                    }))
            })
            .on_click(cx.listener({
                let id = id.clone();
                move |app, _, window, cx| {
                    if split {
                        if !std::mem::take(&mut app.interaction.suppress_sidebar_click) {
                            toggle(&mut app.navigation.folded_checkouts, &id);
                            cx.notify();
                        }
                    } else {
                        app.select_checkout_row(&id, window, cx);
                    }
                }
            }))
            .child(
                Button::new(SharedString::from(format!("fold-checkout-{id}")))
                    .text()
                    .cursor_default()
                    .text_color(sidebar_faint_ink(cx))
                    .small()
                    .compact()
                    .h(px(ROW_HEIGHT))
                    .w(px(DISCLOSURE))
                    .p_0()
                    .when(dragging, |button| button.cursor(gpui_kit::CursorStyle::ClosedHand))
                    .text_color(roles.text_muted)
                    .icon(
                        Icon::new(if folded {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(14.)),
                    )
                    .aria_expanded(!folded)
                    .accessibility_label(format!(
                        "{} {title}",
                        if folded { "Expand" } else { "Collapse" }
                    ))
                    .on_click(cx.listener({
                        let repo_id = repo.id.clone();
                        move |app, event, _, cx| {
                            cx.stop_propagation();
                            if split && matches!(event, gpui_kit::ClickEvent::Mouse(_))
                                && std::mem::take(&mut app.interaction.suppress_sidebar_click)
                            {
                                return;
                            }
                            if plain && app.navigation.folded_repos.remove(&repo_id) {
                                app.navigation.folded_checkouts.remove(&fold_id);
                            } else {
                                toggle(&mut app.navigation.folded_checkouts, &fold_id);
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id(format!("checkout-glyph-{id}"))
                    .test_support()
                    .flex_none()
                    .flex()
                    .items_center()
                    .when(quiet, |icon| {
                        let group = if plain {
                            SharedString::from(format!("repo-heading-{}", repo.id))
                        } else {
                            row_group.clone()
                        };
                        icon.opacity(0.75).group_hover(group, |style| style.opacity(1.))
                    })
                    .child(Icon::new(icon).size(px(ICON)).text_color(if checkout.is_missing {
                        roles.text_disabled
                    } else if active {
                        roles.text
                    } else {
                        roles.text_muted
                    })),
            )
            .child(heading_content.unwrap_or_else(|| {
                div()
                    .id(SharedString::from(format!("checkout-name-{id}")))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    // One line, always: the pointer on the row takes
                    // the room the figures and the close button need,
                    // and a name that no longer fits is cut with an
                    // ellipsis rather than wrapped onto a second line
                    // that spills out of the row and over the one
                    // below it.
                    .whitespace_nowrap()
                    .when(quiet, |label| {
                        label.opacity(0.6).group_hover(row_group.clone(), |style| style.opacity(1.))
                    })
                    .when(active, |label| label.font_weight(gpui_kit::FontWeight::SEMIBOLD))
                    .when(checkout.is_missing, |label| {
                        label.text_color(roles.text_disabled)
                    })
                    .when(compact, |label| label.flex().items_center().gap_1()
                        .child(div().max_w(gpui_kit::relative(0.45)).truncate().child(repo.name.clone()))
                        .child(div().flex_none().text_color(roles.text_muted).child("/"))
                        .child(div().flex_1().min_w_0().truncate().text_color(roles.text_muted).child(name.clone())))
                    .when(!compact, |label| label.child(name)).into_any_element()
            }))
            .when_some(badge, |row, (compact, label, _)| {
                let reserve_close = !split && has_close && line_slot.is_none();
                row.child(
                    div().id(format!("folded-pi-{id}")).test_support()
                        .flex_none().flex().items_center().gap(px(3.))
                        .text_size(px(STATE_TEXT)).text_color(roles.status.warning)
                        .when(compact, |badge| badge.child(Icon::new(IconName::BadgeQuestionMark).size(px(ICON))))
                        .when(reserve_close && row_focused, |badge| badge.mr(px(28.)))
                        .when(reserve_close, |badge| badge.group_hover(row_group.clone(), |style| style.mr(px(28.))))
                        .child(label)
                )
            })
            .map(|row| {
                let counts = line_slot.filter(|_| !plain && !checkout.is_missing).map(|counts| {
                    self.checkout_line_counts((&id, counts), files, &row_group, row_focused, has_close && !compact, cx)
                });
                if split {
                    row.child(div().relative().flex_none().flex().items_center().justify_center()
                        .h(px(ROW_HEIGHT)).min_w(px(ROW_HEIGHT)).mr(px(close_width))
                        .when(counts.is_none(), |slot| {
                            let icon = if status.is_some_and(|status| status.files.is_empty()) {
                                IconName::SquareTerminal
                            } else {
                                IconName::GitCompare
                            };
                            slot.child(div().id(format!("checkout-action-icon-{id}")).test_support()
                                .flex().child(Icon::new(icon).size(px(ICON)).text_color(roles.text_muted)))
                        })
                        .children(counts).child(select))
                } else {
                    row.child(select).children(counts)
                }
            })
            .when(checkout.is_missing, |row| {
                row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(roles.status.danger)
                        .when(has_close && row_focused, |note| note.mr(px(28.)))
                        .when(has_close, |note| note.group_hover(row_group.clone(), |style| style.mr(px(28.))))
                        .child("Directory missing"),
                )
            })
            .when(has_close && checkout.is_missing, |row| {
                let dismiss_id = id.clone();
                row.child(
                    Button::new(SharedString::from(format!("dismiss-missing-{id}")))
                        .ghost()
                        .when(dragging, |button| button.cursor(gpui_kit::CursorStyle::ClosedHand))
                        .absolute()
                        .right(px(8.))
                        .top(px(3.))
                        .h(px(20.))
                        .w(px(20.))
                        .p_0()
                        .opacity(if row_focused { 1. } else { 0. })
                        .group_hover(row_group.clone(), |style| style.opacity(1.))
                        .focus(|style| style.opacity(1.))
                        .icon(Icon::new(IconName::X).size(px(14.)))
                        .accessibility_label(format!(
                            "Dismiss missing checkout {title}; no files are deleted; Git metadata and branch are retained"
                        ))
                        .resting_tooltip(
                            "Remove this missing checkout from the panel; it cannot be restored here. No files are deleted, and Git metadata and branch are retained",
                        )
                        .on_click(cx.listener(move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.request_dismiss_missing_checkout(&dismiss_id, window, cx)
                        })),
                )
            })
            .when(
                has_close && !checkout.is_missing,
                |row| {
                    let actions_id = id.clone();
                    let actions_repo_id = repo.id.clone();
                    // The contextual lifecycle dialog names both reversible archive
                    // and destructive deletion; no row action deletes immediately.
                    row.child(
                        Button::new(SharedString::from(format!("worktree-actions-{id}")))
                            .ghost()
                            .when(dragging, |button| button.cursor(gpui_kit::CursorStyle::ClosedHand))
                            .absolute()
                            .right(px(INSET))
                            .top(px(3.))
                            .h(px(20.))
                            .w(px(20.))
                            .p_0()
                            .opacity(if row_focused { 1. } else { 0. })
                            .group_hover(row_group.clone(), |style| style.opacity(1.))
                            .focus(|style| style.opacity(1.))
                            .icon(Icon::new(IconName::X).size(px(14.)))
                            .accessibility_label(format!(
                                "Archive or delete worktree {title}"
                            ))
                            .resting_tooltip("Archive or delete worktree")
                            .when(split, |button| button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                cx.stop_propagation();
                                app.open_worktree_removal_dialog(
                                    &actions_repo_id,
                                    &actions_id,
                                    window,
                                    cx,
                                )
                            })),
                    )
                },
            );

        row = row.when(
            self.interaction.sidebar_drag.as_ref().is_some_and(|drag| {
                drag.started
                    && drag.target.as_ref().is_some_and(|target| {
                        matches!(target, SidebarDropTarget::Terminal { checkout_id, .. }
                                if checkout_id == &id)
                    })
            }),
            |row| {
                row.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(2.))
                        .bg(roles.accent),
                )
            },
        );
        if !checkout.is_missing && dragging_terminal {
            row = row.child(sidebar_drag_geometry(
                SidebarDropRegion::Append {
                    checkout_id: id.clone(),
                    index: checkout.sessions.len(),
                },
                drag_rows.clone(),
            ));
        }
        if compact {
            row.context_menu(Self::repo_menu(repo.id.clone(), cx.weak_entity()))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    fn workdir_group(
        &self,
        cx: &App,
        checkout_id: &str,
        checkout_row: AnyElement,
        children: Vec<AnyElement>,
        new_terminal_row: Option<AnyElement>,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let group = SharedString::from(format!("checkout-children-{checkout_id}"));
        let guide = div()
            .ml(px(GUIDE_LEFT
                - if self.compact_sidebar() {
                    BRANCH_STEP
                } else {
                    0.
                }))
            .border_l_1()
            .border_color(roles.text_muted.opacity(0.15))
            .group_hover(group.clone(), |style| {
                style.border_color(roles.text_muted.opacity(0.4))
            })
            .children(children);
        div()
            .group(group)
            .flex()
            .flex_col()
            .w_full()
            .child(checkout_row)
            .child(guide)
            .children(new_terminal_row)
            .into_any_element()
    }

    fn session_content(
        &self,
        session: &Session,
        window: &mut Window,
        roles: Roles,
    ) -> Option<(String, String, AnyElement)> {
        let terminal = self.terminals_state.terminals.get(&session.id)?;
        #[cfg(test)]
        SESSION_PRESENTATIONS.set(SESSION_PRESENTATIONS.get() + 1);
        let status = terminal.shell.session.status();
        let busy = status.foreground.running;
        let unknown = status.poll_error.is_some() || status.shell == ShellState::Unknown;
        let program = crate::navigation::foreground_program(status.foreground.app.as_deref());
        let title = session_title(&session.name, status.foreground.app.as_deref());
        let badge = pi_badge(&status);
        let blocked = badge.is_some() && status.pi_task == Some(PiTaskState::Blocked);
        // Pi's own state, read only while Pi is what is in front of
        // the shell: a report left over from a process that is gone
        // is not a report about this row.
        let pi = program == Some(ForegroundProgram::Pi);
        let pi_task = badge.and(status.pi_task);
        let pi_state = pi_row_state(pi_task);
        let pi_note = pi_state.note;
        let failed = !pi
            && matches!(status.shell, ShellState::Running)
            && terminal
                .shell
                .session
                .last_command_exit()
                .is_some_and(|code| code != 0);
        let id = &session.id;
        // The state, in the words the row is read out in. The colour
        // and the glyph say the same thing, and a colour is not
        // something a screen reader reads.
        let state_note: &str = if unknown {
            "state unavailable"
        } else if failed {
            "last command failed"
        } else if matches!(status.shell, ShellState::Exited { .. }) {
            "shell exited"
        } else if blocked {
            "blocked"
        } else if !pi_note.is_empty() {
            pi_note
        } else if busy {
            "process running"
        } else {
            "idle"
        };
        let state_label = session_row_label(&title, state_note);
        let content = if let Some(editing) = self
            .interaction
            .editing
            .as_ref()
            .filter(|edit| &edit.id == id)
        {
            div()
                .flex()
                .items_center()
                .gap(px(ROW_GAP))
                .h(px(ROW_HEIGHT))
                .w_full()
                .child(program.map_or_else(
                    || {
                        Icon::new(IconName::SquareTerminal)
                            .size(px(14.))
                            .text_color(roles.text_muted)
                            .into_any_element()
                    },
                    |program| foreground_program_icon(program, px(14.), roles.text_muted),
                ))
                .child(
                    Input::new(&editing.input)
                        .id(SharedString::from(format!("rename-session-{id}")))
                        .appearance(false)
                        .p_0()
                        .aria_label("Terminal session name")
                        .h(px(ROW_HEIGHT))
                        .w_full()
                        .min_w_0(),
                )
                .into_any_element()
        } else {
            let color = if unknown || blocked {
                roles.status.warning
            } else if pi {
                if pi_state.working {
                    roles.status.success
                } else if pi_state.failed {
                    roles.status.danger_text
                } else {
                    roles.text_muted
                }
            } else if failed {
                roles.status.danger_text
            } else if busy {
                roles.status.success
            } else {
                roles.text_muted
            };
            let working = pi && pi_state.working;
            let id = id.clone();
            let label = title.clone();
            let label_room = self.navigation.sidebar_width - CHILD_TEXT - INSET - CLOSE_SLOT;
            let render = move |window: &Window| {
                let suffix_limit = (label_room - ROW_GAP - 48.).max(0.);
                let name_room = label_room
                    - badge.map_or(0., |text| {
                        sidebar_text_width(window, text, STATE_TEXT)
                            .as_f32()
                            .min(suffix_limit)
                            + ROW_GAP
                    });
                div()
                    .flex()
                    .items_center()
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .min_w_0()
                    .gap(px(ROW_GAP))
                    .child(session_glyph(program, working, blocked, px(ICON), color))
                    .child(
                        div()
                            .id(format!("session-name-{id}"))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            // One line, always: a name that does not
                            // fit is cut with an ellipsis, never
                            // wrapped onto a second line that spills
                            // out of the row.
                            .whitespace_nowrap()
                            .child(sidebar_name(window, &label, name_room)),
                    )
                    .when_some(badge, |row, suffix| {
                        row.child(
                            div()
                                .id(SharedString::from(format!("session-agent-{id}")))
                                .test_support()
                                .flex_shrink_0()
                                .max_w(px(suffix_limit))
                                .truncate()
                                .text_size(px(STATE_TEXT))
                                .text_color(if blocked {
                                    roles.status.warning
                                } else if pi_state.failed {
                                    roles.status.danger_text
                                } else if pi_state.working {
                                    roles.status.success
                                } else {
                                    roles.text_muted
                                })
                                .child(suffix),
                        )
                    })
                    .into_any_element()
            };
            session_visual(
                window,
                gpui_kit::relative(1.).into(),
                px(ROW_HEIGHT),
                render,
            )
        };
        Some((title, state_label, content))
    }

    fn activate_session_row(
        &mut self,
        id: &str,
        directory_available: bool,
        event: &gpui_kit::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.interaction.suppress_sidebar_click) {
            return;
        }
        if directory_available && event.click_count() == 2 {
            self.start_rename(id, window, cx);
        } else {
            let id = id.to_owned();
            self.request_document_transition(
                Box::new(move |app, window, cx| {
                    app.select_session_after_document_decision(&id, window, cx)
                }),
                window,
                cx,
            );
        }
    }

    // Indices only address this frame's model; controls keep their session IDs.
    fn session_slot(
        cx: &Context<Self>,
        (repo, checkout, index): (usize, usize, usize),
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
        state: SidebarRowState,
    ) -> AnyElement {
        let render = cx.processor(move |app, visible, window, cx| {
            let checkout = app.navigation.repos.get(repo)?.checkouts.get(checkout)?;
            let session = checkout.sessions.get(index)?;
            app.session_row(
                window,
                cx,
                checkout,
                (session, index, visible),
                drag_rows.clone(),
                state,
            )
        });
        session_layer(gpui_kit::relative(1.).into(), px(ROW_HEIGHT), render)
    }

    fn session_row(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        checkout: &Checkout,
        (session, session_index, visible): (&Session, usize, bool),
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
        state: SidebarRowState,
    ) -> Option<AnyElement> {
        let SidebarRowState {
            dragging,
            dragging_terminal,
            pane_selected,
            ..
        } = state;
        // A file or a change set is what the pane is showing, so a
        // terminal does not wear the selection with it: one open
        // item leaves one row reading as open, and the session that
        // still holds its shell is not what this window is looking at.
        let selected =
            self.navigation.active_session.as_deref() == Some(&session.id) && !pane_selected;
        let id = &session.id;
        let closing = self.interaction.closing_sessions.contains(id);
        let renaming = self
            .interaction
            .editing
            .as_ref()
            .is_some_and(|edit| edit.id == *id);
        let row_clickable = !closing && !renaming;
        let directory_available = !checkout.is_missing;
        let row_group = SharedString::from(format!("session-row-{id}"));
        // Keep the two tab stops stable across clipping. Once either is
        // focused it gets the full button, including its keyboard actions.
        let controls = window.use_keyed_state(row_group.clone(), cx, |_, cx| {
            (
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
            )
        });
        let (select, close) = controls.read(cx).clone();
        if !visible
            && !window.is_a11y_active()
            && !dragging_terminal
            && row_clickable
            && !select.is_focused(window)
            && !close.is_focused(window)
        {
            let row = div()
                .id(row_group)
                .relative()
                .w_full()
                .h(px(ROW_HEIGHT))
                .child(
                    div()
                        .id(format!("select-session-{id}"))
                        .test_support()
                        .track_focus(&select)
                        .aria_selected(selected)
                        .absolute()
                        .inset_0(),
                )
                .child(
                    div()
                        .id(format!("close-session-{id}"))
                        .test_support()
                        .track_focus(&close)
                        .absolute()
                        .right(px(INSET))
                        .top(px((ROW_HEIGHT - CLOSE_SLOT) / 2.))
                        .size(px(CLOSE_SLOT)),
                );
            return Some(if checkout.is_missing {
                row.into_any_element()
            } else {
                row.context_menu(Self::terminal_menu(
                    id.clone(),
                    checkout.id.clone(),
                    cx.weak_entity(),
                ))
                .into_any_element()
            });
        }
        let roles = Roles::of(cx);
        let (title, state_label, content) = self.session_content(session, window, roles)?;
        let (row_focus, row_focused) = sidebar_row_focus(window, cx, id);
        let id = id.clone();
        let click_id = id.clone();
        let drag_id = id.clone();
        let close_id = id.clone();
        let row_click_id = id.clone();
        let row = div()
            .id(row_group.clone())
            .track_focus(&row_focus)
            .w_full()
            .group(row_group.clone())
            .flex()
            .items_center()
            .relative()
            .pl(px(SESSION_INSET))
            .pr(px(INSET + CLOSE_SLOT))
            .when(
                self.interaction
                    .sidebar_drag
                    .as_ref()
                    .is_some_and(|drag| drag.started && drag.carries_terminal(&id)),
                |row| row.opacity(0.42),
            )
            // Hover refines after the rest style: a selected row
            // answers the pointer with its own state rather than
            // losing the selection while the pointer is on it.
            .hover(|style| style.bg(roles.row_hover(selected)))
            .h(px(ROW_HEIGHT))
            .when(selected, |row| row.bg(roles.row_rest(true)))
            .when(row_clickable, |row| {
                row.on_click(cx.listener(move |app, event, window, cx| {
                    app.activate_session_row(&row_click_id, directory_available, event, window, cx);
                }))
            })
            .when(!renaming, |row| {
                row.child(
                    session_button(format!("select-session-{id}"))
                        .track_focus(&select)
                        .inset_0()
                        .focus_visible(|style| style.border_1().border_color(roles.focus))
                        .aria_selected(selected)
                        .resting_tooltip(state_label.clone())
                        .accessibility_label(state_label)
                        .disabled(closing)
                        .when(dragging && row_clickable && directory_available, |button| {
                            button.cursor(gpui_kit::CursorStyle::ClosedHand)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                                if directory_available {
                                    app.begin_sidebar_drag(&drag_id, event.position, cx);
                                } else {
                                    app.interaction.suppress_sidebar_click = false;
                                }
                            }),
                        )
                        .on_click(cx.listener(move |app, event, window, cx| {
                            cx.stop_propagation();
                            app.activate_session_row(
                                &click_id,
                                directory_available,
                                event,
                                window,
                                cx,
                            );
                        })),
                )
            })
            .child(content)
            .child(
                session_button(format!("close-session-{id}"))
                    .track_focus(&close)
                    .right(px(INSET))
                    .top(px((ROW_HEIGHT - CLOSE_SLOT) / 2.))
                    .size(px(CLOSE_SLOT))
                    .text_color(if closing {
                        roles.text_disabled
                    } else {
                        roles.text
                    })
                    .opacity(if row_focused { 1. } else { 0. })
                    .group_hover(row_group.clone(), |style| style.opacity(1.))
                    .hover(|style| style.bg(roles.hover))
                    .active(|style| style.bg(roles.pressed))
                    .focus(|style| style.opacity(1.))
                    .focus_visible(|style| style.border_1().border_color(roles.focus))
                    .child(session_visual(
                        window,
                        gpui_kit::rems(1.).into(),
                        window.rem_size(),
                        |_| Icon::new(IconName::X).size_4().into_any_element(),
                    ))
                    .resting_tooltip("Close terminal")
                    .accessibility_label(format!("Close terminal session: {title}"))
                    .disabled(closing)
                    .when(dragging && !closing, |button| {
                        button.cursor(gpui_kit::CursorStyle::ClosedHand)
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.request_close_terminal(&close_id, window, cx)
                    })),
            );
        if checkout.is_missing {
            return Some(row.into_any_element());
        }
        Some(
            row.when(
                self.interaction
                    .sidebar_drag
                    .as_ref()
                    .is_some_and(|drag| dragging_terminal && !drag.carries_terminal(&session.id)),
                |row| {
                    row.child(sidebar_drag_geometry(
                        SidebarDropRegion::Session {
                            checkout_id: checkout.id.clone(),
                            index: session_index,
                        },
                        drag_rows.clone(),
                    ))
                },
            )
            .context_menu(Self::terminal_menu(
                id,
                checkout.id.clone(),
                cx.weak_entity(),
            ))
            .into_any_element(),
        )
    }

    fn view_row(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        pin: &ViewPin,
        title: &str,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let open = pin.clone();
        let close = pin.clone();
        let temporary = self.navigation.is_preview(pin);
        let word = match pin.kind {
            ViewKind::Preview if temporary => "Preview",
            ViewKind::Preview => "File",
            ViewKind::Diff => "Diff",
        };
        let path = pin.path.as_deref().unwrap_or("All changes");
        let view_key = match (pin.kind, pin.path.as_deref()) {
            (ViewKind::Diff, Some(path)) => format!("diff:{path}"),
            (ViewKind::Diff, None) => "changes".to_owned(),
            _ => path.to_owned(),
        };
        // The leaf is more useful than an ellipsis followed by part
        // of the leaf. The full path stays on the row control.
        let room = self.navigation.sidebar_width
            - CHILD_TEXT
            - INSET
            - CLOSE_SLOT
            - ROW_GAP
            - sidebar_text_width(window, word, STATE_TEXT).as_f32();
        let name = item_path(window, path, room);
        let description = match (pin.kind, pin.path.as_deref()) {
            (ViewKind::Preview, Some(path)) => {
                format!("Preview of {path} in {title}")
            }
            (ViewKind::Preview, None) => format!("Preview in {title}"),
            (ViewKind::Diff, Some(path)) => format!("Diff of {path} in {title}"),
            (ViewKind::Diff, None) => format!("Diff of the changes in {title}"),
        };
        let description = if temporary {
            format!("{description} · Double-click to keep open")
        } else {
            description
        };
        let selected = self.shows_view(pin)
            && (self.frame.appearance.open_items
                || pin.kind != ViewKind::Diff
                || self.diff_pane.note_target.is_none());
        let row_group =
            SharedString::from(format!("view-row-{}-{word}-{view_key}", pin.checkout_id));
        let (row_focus, row_focused) = sidebar_row_focus(window, cx, &row_group);
        let icon: AnyElement = match pin.path.as_deref() {
            Some(path) => file_icons::element(
                "view-icon",
                path.rsplit('/').next().unwrap_or(path),
                false,
                px(14.),
                &roles,
            )
            .into_any_element(),
            None => Icon::new(IconName::GitCompare)
                .size(px(14.))
                .text_color(roles.text_muted)
                .into_any_element(),
        };
        div()
            .id(row_group.clone())
            .test_support()
            .track_focus(&row_focus)
            .group(row_group.clone())
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .pl(px(SESSION_INSET))
            .pr(px(INSET))
            .gap(px(ROW_GAP))
            // The same retained-while-hovered selection the
            // terminal rows wear, and for the same reason:
            // this row is what the pane is showing.
            .hover(|style| style.bg(roles.row_hover(selected)))
            .when(selected, |row| row.bg(roles.row_rest(true)))
            .child(
                Button::new(SharedString::from(format!("select-view-{view_key}")))
                    .text()
                    .cursor_default()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .p_0()
                    .aria_selected(selected)
                    .resting_tooltip(description.clone())
                    .accessibility_label(description)
                    .on_click(
                        cx.listener(move |app, event: &gpui_kit::ClickEvent, window, cx| {
                            cx.stop_propagation();
                            if ViewOpen::from_click(event) == ViewOpen::Keep {
                                app.navigation.pin_view(open.clone());
                                cx.notify();
                            }
                            app.open_pinned_view(&open, window, cx);
                        }),
                    ),
            )
            .child(icon)
            .child(
                div()
                    .flex_none()
                    .text_size(px(STATE_TEXT))
                    .text_color(roles.text_muted)
                    .child(word),
            )
            .when(!name.is_empty(), |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pr(px(20.))
                        .truncate()
                        .text_ellipsis_middle()
                        .when(temporary, |name| name.italic())
                        .text_color(roles.text)
                        .child(name),
                )
            })
            .child(
                Button::new(SharedString::from(format!("close-view-{view_key}")))
                    .ghost()
                    .absolute()
                    .right(px(8.))
                    .top(px(3.))
                    .h(px(20.))
                    .w(px(20.))
                    .p_0()
                    .opacity(if row_focused { 1. } else { 0. })
                    .group_hover(row_group.clone(), |style| style.opacity(1.))
                    .focus(|style| style.opacity(1.))
                    .icon(Icon::new(IconName::X).size(px(14.)))
                    .resting_tooltip("Close this view")
                    .accessibility_label("Close this view")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.close_pinned_view(close.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    fn item_row(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        item: OpenItem,
        title: &str,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let label = item.label();
        let has_notes = item.kind == OpenKind::Diff;
        let note_icon_size = 14.;
        let close_key = (item.checkout_id.clone(), item.path.clone());
        let note_icon_room = if has_notes { note_icon_size + 7. } else { 32. };
        let marker = if has_notes {
            item.marker()
        } else {
            "●".to_owned()
        };
        let name = item_path(
            window,
            &item.path,
            self.navigation.sidebar_width
                - CHILD_TEXT
                - INSET
                - note_icon_room
                - ROW_GAP
                - sidebar_text_width(window, &marker, STATE_TEXT).as_f32(),
        );
        // The tooltip and accessible name always include the complete path.
        let what = match item.kind {
            OpenKind::Document => "unsaved edits",
            OpenKind::Diff => "review notes",
        };
        let description = format!("{what} in {title}: {label}");
        let selected = item.shown_by(self);
        let row_group = SharedString::from(format!("item-row-{label}"));
        div()
            .id(row_group.clone())
            .test_support()
            .group(row_group)
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .pl(px(SESSION_INSET))
            .pr(px(INSET))
            .gap(px(ROW_GAP))
            // The same retained-while-hovered selection the
            // terminal rows wear, and for the same reason: this
            // row is what the pane is showing, so the pointer
            // crossing it must not make it look like anything else.
            .hover(|style| style.bg(roles.row_hover(selected)))
            .when(selected, |row| row.bg(roles.row_rest(true)))
            // The same overlay the session rows use: the row is
            // one target with a focus ring, a tooltip and an
            // accessible name, not a label and a neighbour that
            // happen to agree.
            .child(
                Button::new(SharedString::from(format!("select-item-{label}")))
                    .text()
                    .cursor_default()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .p_0()
                    .aria_selected(selected)
                    .resting_tooltip(description.clone())
                    .accessibility_label(description)
                    .on_click(cx.listener({
                        let item = item.clone();
                        move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.request_open_item(item.clone(), window, cx)
                        }
                    })),
            )
            .child(file_icons::element(
                format!("item-icon-{label}"),
                item.file(),
                false,
                px(14.),
                &roles,
            ))
            .child(
                div()
                    .id(format!("item-name-{label}"))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(name),
            )
            .child(
                div()
                    .id(format!("item-state-{label}"))
                    .test_support()
                    .flex_none()
                    .text_size(px(STATE_TEXT))
                    .text_color(if has_notes {
                        roles.text_muted
                    } else {
                        roles.status.warning
                    })
                    .child(marker),
            )
            .when(!has_notes, |row| row.pr(px(32.)))
            .when(!has_notes, |row| {
                row.child(
                    Button::new(SharedString::from(format!("close-view-{}", close_key.1)))
                        .ghost()
                        .absolute()
                        .right(px(8.))
                        .top(px(3.))
                        .h(px(20.))
                        .w(px(20.))
                        .p_0()
                        .icon(Icon::new(IconName::X).size(px(14.)))
                        .resting_tooltip("Close edited file")
                        .accessibility_label(format!("Close {}", close_key.1))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.request_file_close(close_key.clone(), window, cx);
                        })),
                )
            })
            .when(has_notes, |row| {
                row.child(
                    div()
                        .id(format!("item-review-icon-{label}"))
                        .test_support()
                        .flex_none()
                        .child(
                            Icon::new(IconName::MessageSquare)
                                .size(px(note_icon_size))
                                .text_color(roles.text_muted),
                        ),
                )
            })
            .into_any_element()
    }

    fn pending_row(cx: &App, checkout_id: &str, title: &str) -> AnyElement {
        let roles = Roles::of(cx);
        div()
            .pl(px(SESSION_INSET))
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .pl(px(SESSION_INSET))
            .gap(px(ROW_GAP))
            .text_color(roles.text_muted)
            .child(Icon::new(IconName::LoaderCircle).size(px(ICON)))
            .child(
                div()
                    .id(SharedString::from(format!("pending-{checkout_id}")))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(format!("Starting terminal in {title}…")),
            )
            .into_any_element()
    }

    fn new_terminal_row(
        &self,
        cx: &mut Context<Self>,
        checkout: &Checkout,
        title: &str,
        drag_rows: Rc<RefCell<Vec<SidebarRowBounds>>>,
        state: SidebarRowState,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let SidebarRowState {
            dragging,
            dragging_terminal,
            ..
        } = state;
        let create_id = checkout.id.clone();
        div()
            .relative()
            .w_full()
            .hover(|style| style.bg(roles.hover))
            .when(dragging_terminal, |row| {
                row.child(sidebar_drag_geometry(
                    SidebarDropRegion::Append {
                        checkout_id: checkout.id.clone(),
                        index: checkout.sessions.len(),
                    },
                    drag_rows.clone(),
                ))
            })
            .child(
                // The hit area spans the panel; the plus aligns with terminal icons.
                BaseButton::new(SharedString::from(format!("new-terminal-{}", checkout.id)))
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .p_0()
                    .justify_center()
                    .when(dragging, |button| {
                        button.cursor(gpui_kit::CursorStyle::ClosedHand)
                    })
                    .text_color(sidebar_faint_ink(cx))
                    .hover(|style| style.text_color(roles.text))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "new-terminal-content-{}",
                                checkout.id
                            )))
                            .test_support()
                            .flex()
                            .w_full()
                            .pl(px(CHILD_ICON
                                - if self.compact_sidebar() {
                                    BRANCH_STEP
                                } else {
                                    0.
                                }))
                            .items_center()
                            .gap(px(ROW_GAP))
                            .child(Icon::new(IconName::Plus).size(px(ICON)))
                            .child(
                                div()
                                    .id(format!("new-terminal-label-{}", checkout.id))
                                    .test_support()
                                    .child("New terminal"),
                            ),
                    )
                    .accessibility_label(format!("New terminal for {title}"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.request_terminal(&create_id, window, cx)
                    })),
            )
            .into_any_element()
    }

    fn sidebar_drag_ghost(&self) -> Option<((f32, f32), String, bool)> {
        self.interaction
            .sidebar_drag
            .as_ref()
            .filter(|drag| drag.started)
            .and_then(|drag| {
                let name = match &drag.kind {
                    SidebarDragKind::Terminal { session_id, .. } => {
                        let session = self.navigation.session(session_id)?;
                        self.terminals_state
                            .terminals
                            .get(&session.id)
                            .map(|terminal| {
                                let status = terminal.shell.session.status();
                                session_title(&session.name, status.foreground.app.as_deref())
                            })
                            .unwrap_or_else(|| session.name.clone())
                    }
                    SidebarDragKind::Workdir { repo_id } => self
                        .navigation
                        .repos
                        .iter()
                        .find(|repo| &repo.id == repo_id)
                        .map(|repo| repo.name.clone())?,
                };
                Some((drag.position, name, drag.is_terminal()))
            })
    }

    fn sidebar_panel(
        &self,
        cx: &mut Context<Self>,
        rows: Vec<AnyElement>,
        drag_dispatcher: Option<AnyElement>,
        ghost: Option<((f32, f32), String, bool)>,
        dragging: bool,
        count: usize,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let open = self.frame.appearance.open_items;
        let tabs = crate::inspector::panel_tabs(roles)
            .child(crate::inspector::inspector_tab(
                "sidebar-workspaces",
                "Workspaces",
                None,
                !open,
                roles,
                cx.listener(|app, _, window, cx| app.set_open_items(false, window, cx)),
            ))
            .child(crate::inspector::inspector_tab(
                "sidebar-open",
                "Open",
                Some(count),
                open,
                roles,
                cx.listener(|app, _, window, cx| app.set_open_items(true, window, cx)),
            ));
        let header = panel_header_row(tabs).child(
            panel_action("add-workspace")
                .icon(IconName::Plus)
                .accessibility_label("Open directory")
                .resting_tooltip(format!(
                    "Open directory — {}",
                    crate::app::OPEN_DIRECTORY_HINT
                ))
                .disabled(self.interaction.opening || self.interaction.closing || dragging)
                .on_click(cx.listener(|app, _, window, cx| {
                    app.choose_directory(window, cx);
                })),
        );
        div()
            .id("navigation-panel")
            .test_support()
            .relative()
            .h_full()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .min_h_0()
            .text_size(px(ROW_TEXT_PX))
            .font_family(UI_FONT_FAMILY)
            .text_color(roles.text)
            .when(dragging, |panel| {
                panel.cursor(gpui_kit::CursorStyle::ClosedHand)
            })
            .bg(self.frame.material.panel(&roles))
            .child(
                panel_header(roles, header)
                    .id("workspaces-heading")
                    .test_support(),
            )
            .child(
                div()
                    .id("navigation-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.frame.scroll)
                    .children(rows)
                    .vertical_scrollbar(&self.frame.scroll),
            )
            .when_some(drag_dispatcher, |panel, dispatcher| panel.child(dispatcher))
            .when_some(ghost, |panel, (position, name, terminal)| {
                panel.child(
                    gpui_kit::deferred(
                        gpui_kit::anchored()
                            .position(gpui_kit::point(px(position.0 + 14.), px(position.1 + 14.)))
                            .snap_to_window()
                            .child(
                                div()
                                    .id("terminal-drag-ghost")
                                    .font_family(UI_FONT_FAMILY)
                                    .text_color(roles.text)
                                    .max_w(px(240.))
                                    .h(px(ROW_HEIGHT))
                                    .rounded(px(CONTROL_RADIUS))
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .text_size(px(13.))
                                    .px(px(12.))
                                    .border_1()
                                    .border_color(roles.accent)
                                    .bg(roles.surface_raised)
                                    .shadow_md()
                                    .child(
                                        Icon::new(if terminal {
                                            IconName::SquareTerminal
                                        } else {
                                            IconName::Folder
                                        })
                                        .size(px(14.)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(name),
                                    ),
                            ),
                    )
                    .with_priority(1),
                )
            })
            .into_any_element()
    }
}
