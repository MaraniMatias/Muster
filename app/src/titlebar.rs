//! The crumb line, and the searchable menu each crumb opens.
//!
//! The bar across the top of the window is the sidebar read sideways: a crumb
//! names one level of it and opens the list of that level. So this module owns
//! three things that belong together — the crumb, the menu behind it, and the
//! rule that says how much room a name may take before it gives up segments.
//!
//! The bar's own chrome — the traffic-light room, the client-side frame, the
//! controls, the drag of empty space — is `TitleBar`'s, and is not restyled here.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    command::{Command, CommandGroup, CommandItem, CommandState},
    popover::Popover,
    Disableable, Icon, IndexPath, Sizable, TitleBar,
};
use gpui_kit::{
    div, prelude::FluentBuilder, px, AnyElement, App, Context, Entity, Focusable,
    InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString, Styled,
    TestSupportExt, Window,
};
use muster_core::navigation::DiffOrigin;
use muster_core::workspace::{Repo, RepoKind};

use crate::app::{
    fitted_name, sidebar_faint_ink, sidebar_text_width, TerminalWindow, UI_FONT_FAMILY,
};
use crate::file_icons;
use crate::navigation::{checkout_title, ForegroundProgram};
use crate::sidebar::{foreground_program_icon, shortcut_hint};
use crate::theme::{
    compact::{CONTROL_HEIGHT, HEADER_HEIGHT, INSET, ROW_TEXT_PX},
    Roles,
};
use crate::tooltip::RestingTooltip;

#[cfg(target_os = "macos")]
const TOGGLE_PANELS_SHORTCUT: &str = "⌘/";
#[cfg(not(target_os = "macos"))]
const TOGGLE_PANELS_SHORTCUT: &str = "Ctrl+/";
const SEPARATOR_PX: f32 = 12.;
const CRUMB_GAP: f32 = 4.;
const CRUMB_CHROME: f32 = 8. + 12. + CRUMB_GAP;
const MENU_CARET: f32 = 10. + CRUMB_GAP;
const DRAG_MIN: f32 = 48.;
const WIDE_WINDOW: f32 = 1140.;
const DEV_BADGE: f32 = 42.;
const MAC_CONTROLS: f32 = 80.;

fn crumb_separator(cx: &App) -> AnyElement {
    Icon::new(IconName::ChevronRight)
        .size(px(SEPARATOR_PX))
        .text_color(sidebar_faint_ink(cx))
        .into_any_element()
}

/// Match the folder, branch and active item to the navigation tree.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum CrumbGlyph {
    Named(IconName),
    Program(ForegroundProgram),
    File(String),
}

/// The glyph `crumb` wears, given the file `file` names when it names one.
pub(crate) fn crumb_glyph(crumb: Crumb, file: Option<&str>) -> CrumbGlyph {
    match crumb {
        Crumb::Workdir => CrumbGlyph::Named(IconName::Folder),
        Crumb::Worktree => CrumbGlyph::Named(IconName::GitBranch),
        // The base a change set is measured from is not a level of the sidebar,
        // so it wears the glyph of the comparison itself rather than the branch's.
        Crumb::Origin => CrumbGlyph::Named(IconName::GitCompare),
        // A whole change set names no file, and neither does a terminal, so both keep the glyph
        // they have always had rather than reaching for an icon nothing is drawn from.
        Crumb::Item => match file {
            Some(name) => CrumbGlyph::File(name.to_owned()),
            None => CrumbGlyph::Named(IconName::SquareTerminal),
        },
    }
}

impl CrumbGlyph {
    fn shows_caret(&self) -> bool {
        matches!(
            self,
            Self::Program(_) | Self::Named(IconName::SquareTerminal | IconName::GitCompare)
        )
    }

    fn chrome(&self) -> f32 {
        CRUMB_CHROME + if self.shows_caret() { MENU_CARET } else { 0. }
    }
}

/// The button a crumb is drawn as.
///
/// The fitted name is what the line has room for at the current width; the
/// whole name is what the crumb answers to on hover and to a screen reader, so
/// a crumb that gave up segments is still the name it names.
fn titlebar_crumb(
    window: &Window,
    id: &'static str,
    label: &str,
    budget: f32,
    glyph: &CrumbGlyph,
    color: gpui_kit::Hsla,
    roles: Roles,
) -> Button {
    let fitted = fitted_name(
        window,
        label,
        (budget - glyph.chrome()).max(0.),
        ROW_TEXT_PX,
    );
    let icon = match glyph {
        CrumbGlyph::Named(name) => Icon::new(*name).size(px(12.)).into_any_element(),
        CrumbGlyph::Program(program) => foreground_program_icon(*program, px(12.), color),
        CrumbGlyph::File(name) => {
            file_icons::element(format!("{id}-icon"), name, false, px(12.), &roles)
                .into_any_element()
        }
    };
    Button::new(id)
        .ghost()
        .small()
        .h(px(CONTROL_HEIGHT))
        .px(px(4.))
        .max_w(px(budget))
        .text_color(color)
        .resting_tooltip(label.to_owned())
        .accessibility_label(label.to_owned())
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(CRUMB_GAP))
                .font_family(UI_FONT_FAMILY)
                .text_size(px(ROW_TEXT_PX))
                .line_height(px(18.))
                .child(icon)
                .child(div().min_w_0().truncate().child(fitted))
                .when(glyph.shows_caret(), |row| {
                    row.child(Icon::new(IconName::ChevronDown).size(px(10.)))
                }),
        )
}

fn titlebar_crumb_width(window: &Window, label: &str, glyph: &CrumbGlyph) -> f32 {
    glyph.chrome() + sidebar_text_width(window, label, ROW_TEXT_PX).as_f32()
}

fn titlebar_crumb_min_width(glyph: &CrumbGlyph) -> f32 {
    glyph.chrome() + 8.
}

fn titlebar_worktree_title(repo: &Repo, checkout: &muster_core::workspace::Checkout) -> String {
    if repo.kind == RepoKind::Git && checkout.branch.is_none() {
        "Detached".into()
    } else {
        checkout_title(repo, checkout)
    }
}

fn shrink_titlebar_crumb(width: &mut f32, minimum: f32, excess: &mut f32) {
    let removed = (*width - minimum).max(0.).min(*excess);
    *width -= removed;
    *excess -= removed;
}

/// The search state of one crumb menu.
///
/// One state per crumb rather than one per bar: two menus sharing a query would
/// show each other's search in the other's field.
fn titlebar_command_state(window: &mut Window, cx: &mut App, key: &str) -> Entity<CommandState> {
    window.use_keyed_state(
        SharedString::from(format!("titlebar-{key}")),
        cx,
        CommandState::new,
    )
}

fn titlebar_menu_popover(cx: &App, id: &'static str) -> Popover {
    let roles = Roles::of(cx);
    Popover::new(id)
        .appearance(false)
        .w(px(288.))
        // Zed's overlay: rounded 8px with a 4px inset, which is what keeps a
        // row from painting over the corner the panel rounds off. The panel's
        // own rows are square because the toolkit's Command bleeds them to the
        // edge; this is the padding that makes a rounded edge possible.
        .p(px(4.))
        .bg(roles.surface_raised)
        .border_1()
        .border_color(roles.border_strong)
        .rounded(px(8.))
        .font_family(UI_FONT_FAMILY)
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(roles.text)
}

/// One crumb menu opening or closing.
///
/// The open name lives on the window rather than in the menu, so opening one
/// crumb closes the others instead of stacking them. A close only clears the
/// name if it is this crumb's: two popovers report their state in the same
/// gesture sometimes, and the last one to answer must not erase the other's.
fn crumb_opened(
    crumb: Crumb,
    view: gpui_kit::WeakEntity<TerminalWindow>,
    focus: gpui_kit::FocusHandle,
) -> impl Fn(&bool, &mut Window, &mut App) {
    move |open, window, cx| {
        let _ = view.update(cx, |app, cx| {
            if *open {
                app.interaction.open_crumb = Some(crumb);
            } else if app.interaction.open_crumb == Some(crumb) {
                app.interaction.open_crumb = None;
            }
            cx.notify();
        });
        if *open {
            focus.focus(window, cx);
        }
    }
}

/// A crumb's searchable menu: one group of rows under a search field, with the
/// action that makes another one at its foot.
///
/// The action is in the footer rather than among the rows because a search must
/// not be able to filter away the one row that is not a choice between the
/// things on the list.
fn crumb_menu(
    state: &Entity<CommandState>,
    rows: Rc<Vec<CrumbRow>>,
    placeholder: &'static str,
    group: &'static str,
    action: Option<Rc<dyn Fn() -> Button>>,
    view: gpui_kit::WeakEntity<TerminalWindow>,
    cx: &App,
) -> Command {
    let roles = Roles::of(cx);
    let selected_row = state
        .read(cx)
        .selected_index()
        .map(|index| index.row)
        .filter(|index| rows.get(*index).is_some_and(|row| !row.disabled))
        .or_else(|| rows.iter().position(|row| !row.disabled));
    let selected_row = Rc::new(Cell::new(selected_row));
    let items = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let label = row.label.clone();
            let hint = row.hint.clone();
            let tooltip = row.tooltip.clone();
            let icon = row.icon;
            let checked = row.checked;
            let disabled = row.disabled;
            let selected_row = selected_row.clone();
            CommandItem::new()
                .label(label.clone())
                .keywords(row.keywords.clone())
                .disabled(disabled)
                .child(move |_, _| {
                    let selected = selected_row.get() == Some(index);
                    div()
                        .id(SharedString::from(format!("crumb-menu-row-{index}")))
                        .test_support()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .mx(px(-8.))
                        .my(px(-6.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(if selected {
                            roles.selected
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .bg(if selected && !disabled {
                            roles.selected
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .items_center()
                        .gap(px(16.))
                        .when(disabled, |row| {
                            row.cursor(gpui_kit::CursorStyle::OperationNotAllowed)
                        })
                        // Hover refines after the rest style, so a selected row
                        // needs its own answer or it stops being selected for
                        // exactly as long as the pointer is on it.
                        .when(!disabled, |row| {
                            row.hover(|style| {
                                style.bg(if selected {
                                    roles.selected_hover
                                } else {
                                    roles.hover
                                })
                            })
                        })
                        .child(Icon::new(icon).size_4().text_color(if disabled {
                            roles.text_disabled
                        } else {
                            roles.text_muted
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .font_family(UI_FONT_FAMILY)
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(if disabled {
                                    roles.text_disabled
                                } else {
                                    roles.text
                                })
                                .child(label.clone()),
                        )
                        .when_some(hint.clone(), |this, hint| {
                            this.child(
                                div()
                                    .id(SharedString::from(format!("crumb-menu-hint-{index}")))
                                    .test_support()
                                    .ml_auto()
                                    .min_w_0()
                                    .max_w(px(112.))
                                    .text_ellipsis()
                                    .font_family(UI_FONT_FAMILY)
                                    .text_size(px(11.))
                                    .line_height(px(14.))
                                    .text_color(roles.text_muted)
                                    .child(hint),
                            )
                        })
                        .when_some(tooltip.clone(), |row, path| row.resting_tooltip(path))
                        .when(checked, |this| {
                            this.child(Icon::new(IconName::Check).size_3().text_color(roles.accent))
                        })
                })
        })
        .collect::<Vec<_>>();
    // Command reports the original item index within this one group; filtering
    // changes visibility, not the row used to resolve the target.
    let targets = rows
        .iter()
        .map(|row| row.target.clone())
        .collect::<Vec<_>>();
    let mut menu = Command::new(state)
        .placeholder(placeholder)
        .max_h(px(300.))
        .bordered(false)
        .font_family(UI_FONT_FAMILY)
        .text_size(px(13.))
        .line_height(px(18.))
        .bg(gpui_kit::transparent_black())
        .text_color(roles.text)
        .group(CommandGroup::new().label(group).items(items));
    menu = match action {
        Some(action) => menu.footer(move |_, _, _| {
            div()
                .w_full()
                // Match Command's rem-based list inset at every interface scale.
                .px_1()
                .pt(px(4.))
                .pb(px(4.))
                .child(
                    div()
                        .id("crumb-menu-separator")
                        .test_support()
                        .w_full()
                        .h(px(1.))
                        .bg(roles.border),
                )
                .child(
                    action()
                        .compact()
                        .ghost()
                        .w_full()
                        .justify_start()
                        .h(px(28.))
                        .px(px(8.))
                        .font_family(UI_FONT_FAMILY)
                        .text_size(px(13.))
                        .line_height(px(18.)),
                )
        }),
        None => menu,
    };
    let selected_row = selected_row.clone();
    menu.on_select(move |index: IndexPath, _, _| selected_row.set(Some(index.row)))
        .on_confirm(move |index: IndexPath, window, cx| {
            let Some(target) = targets.get(index.row) else {
                return;
            };
            let target = target.clone();
            let _ = view.update(cx, |app, cx| app.select_crumb_row(target, window, cx));
        })
}

/// What a crumb names, and so which of the three menus is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Crumb {
    /// The workdir: the repository, or the plain directory it is.
    Workdir,
    /// The worktree of that repository, which only a Git one has.
    Worktree,
    /// What is open inside the workdir.
    Item,
    /// What a whole change set is measured from.
    Origin,
}

/// What a crumb menu does with the row that was confirmed.
#[derive(Clone)]
pub(crate) enum CrumbTarget {
    /// A session or a checkout, which the sidebar names.
    Navigation(String),
    View(crate::app::ViewPin),
    Note(crate::sidebar::OpenItem),
    /// An origin a change set can be measured from.
    Origin(DiffOrigin),
}

/// One row of a searchable crumb menu.
///
/// The words behind the name are what a search matches on: two worktrees of one
/// repository have the same kind of name and no other thing to tell them apart.
pub(crate) struct CrumbRow {
    label: String,
    hint: Option<String>,
    tooltip: Option<String>,
    icon: IconName,
    keywords: Vec<String>,
    checked: bool,
    disabled: bool,
    target: CrumbTarget,
}

impl TerminalWindow {
    /// Use the same view slots and note grouping as the active workdir.
    fn session_rows(&self, checkout_id: &str) -> Rc<Vec<CrumbRow>> {
        let mut rows = Vec::new();
        let Some(checkout) = self.navigation.checkout(checkout_id) else {
            return Rc::new(rows);
        };
        let mut views = self.navigation.views_in(checkout_id).peekable();
        let items = self.items_in(checkout_id);
        let visible = self.shows_pinned_view();
        let mut sessions = checkout.sessions.iter();
        for index in 0..=self.navigation.slot_count(checkout_id) {
            while let Some((_, pin)) = views.next_if(|(before, _)| *before <= index) {
                let path = pin.path.as_deref().unwrap_or("All changes");
                let document = pin.kind == crate::app::ViewKind::Preview;
                let edited = document
                    && items.iter().any(|item| {
                        item.kind == crate::sidebar::OpenKind::Document && item.path == path
                    });
                let label = if edited {
                    format!("{path} (edited)")
                } else if document {
                    path.to_owned()
                } else {
                    format!("Diff · {path}")
                };
                rows.push(CrumbRow {
                    checked: self.shows_view(pin)
                        && (document || self.diff_pane.note_target.is_none()),
                    icon: if document {
                        IconName::File
                    } else {
                        IconName::GitCompare
                    },
                    hint: None,
                    tooltip: Some(label.clone()),
                    keywords: Vec::new(),
                    disabled: false,
                    label,
                    target: CrumbTarget::View(pin.clone()),
                });
            }
            if !self.navigation.pending_slot(checkout_id, index)
                && let Some(session) = sessions.next()
                && self.terminals_state.terminals.contains_key(&session.id)
            {
                rows.push(CrumbRow {
                    label: self.session_label(session),
                    icon: IconName::SquareTerminal,
                    hint: None,
                    tooltip: None,
                    keywords: vec![session.name.clone()],
                    disabled: self.interaction.closing_sessions.contains(&session.id),
                    checked: !visible
                        && self.navigation.active_session.as_ref() == Some(&session.id),
                    target: CrumbTarget::Navigation(session.id.clone()),
                });
            }
        }
        for note in items
            .into_iter()
            .filter(|item| item.kind == crate::sidebar::OpenKind::Diff)
        {
            rows.push(CrumbRow {
                checked: note.shown_by(self),
                icon: IconName::MessageSquare,
                hint: None,
                tooltip: Some(note.label()),
                keywords: vec!["notes".into()],
                disabled: false,
                label: note.label(),
                target: CrumbTarget::Note(note),
            });
        }
        Rc::new(rows)
    }

    fn select_crumb_row(
        &mut self,
        target: CrumbTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            CrumbTarget::Navigation(id) => self.select_crumb_target(&id, window, cx),
            CrumbTarget::Origin(origin) => {
                self.close_crumb_menu(cx);
                self.set_diff_origin(origin, cx);
            }
            CrumbTarget::View(pin) => {
                self.close_crumb_menu(cx);
                self.open_pinned_view(&pin, window, cx);
            }
            CrumbTarget::Note(note) => {
                self.close_crumb_menu(cx);
                self.request_open_item(note, window, cx);
            }
        }
    }

    fn close_crumb_menu(&mut self, cx: &mut Context<Self>) {
        self.interaction.open_crumb = None;
        cx.notify();
    }

    fn select_crumb_target(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = target.to_owned();
        self.request_document_transition(
            Box::new(move |app, window, cx| app.select_crumb_target_now(&target, window, cx)),
            window,
            cx,
        );
    }

    fn select_crumb_target_now(
        &mut self,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_crumb_menu(cx);
        if self.interaction.closing_sessions.contains(target)
            || (!self.navigation.select_session(target) && !self.navigation.select_checkout(target))
        {
            return;
        }
        self.clear_document(cx);
        self.diff_pane.open_diff = None;
        self.persist();
        self.refresh_diff_totals(cx);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// The bar across the top: the window's own chrome, the crumb line over it,
    /// and the actions at its far end.
    ///
    /// What belongs to the window rather than to the app is `TitleBar`'s: the
    /// macOS traffic-light room, the client-side frame and the controls on it,
    /// the drag of empty space and the double-click that zooms. The crumb line
    /// is the app's, and it is the sidebar read sideways — each crumb names one
    /// level of it and opens the list of that level.
    pub(crate) fn titlebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let roles = Roles::of(cx);
        let comparison_checkout = self
            .diff_pane
            .open_diff
            .as_ref()
            .filter(|(id, path)| {
                path.is_none() && Some(id) == self.navigation.active_checkout.as_ref()
            })
            .map(|(id, _)| id.clone());
        let active = self
            .navigation
            .active_checkout
            .as_deref()
            .and_then(|id| self.navigation.checkout(id));
        let repo = active.and_then(|checkout| {
            self.navigation
                .repos
                .iter()
                .find(|repo| repo.checkouts.iter().any(|item| item.id == checkout.id))
        });
        let dev = muster_core::profile::Profile::active() == muster_core::profile::Profile::Dev;
        let badge_width = if dev { DEV_BADGE } else { 0. };
        let width = window.viewport_size().width.as_f32();
        let labelled = width >= WIDE_WINDOW;
        // GPUI owns the traffic lights / native window controls. Align the
        // path with the work area only when labels and drag space still fit.
        let (panels_action, panels_width) = self.titlebar_panels_action(window, labelled, cx);
        let leading = self.titlebar_leading_width(window, panels_width + INSET + badge_width);
        // Reserve the native controls even while they are hidden, so
        // entering fullscreen doesn't change which labels fit.
        let controls = if cfg!(target_os = "macos") {
            MAC_CONTROLS
        } else {
            156.
        };
        let actions = if labelled { 236. } else { 80. };
        let share = (width - leading - controls - actions - DRAG_MIN)
            .min(width * 0.7)
            .max(0.);
        let worktree_label = active
            .zip(repo)
            .filter(|(_, repo)| repo.kind == RepoKind::Git)
            .map(|(checkout, repo)| titlebar_worktree_title(repo, checkout));
        let (document_is_active, item_label, item_glyph) =
            self.titlebar_item_state(comparison_checkout.as_deref());
        let (repo_budget, worktree_budget, item_budget) = Self::titlebar_crumb_budgets(
            window,
            share,
            repo,
            worktree_label.as_deref(),
            item_label.as_deref(),
            &item_glyph,
        );
        let mut crumbs = Vec::<AnyElement>::new();
        if let (Some(checkout), Some(repo)) = (active, repo) {
            crumbs.push(self.titlebar_workdir_crumb(window, cx, repo, repo_budget));
            if repo.kind == RepoKind::Git {
                crumbs.push(crumb_separator(cx));
                crumbs.push(self.titlebar_worktree_crumb(
                    window,
                    cx,
                    repo,
                    worktree_label.as_deref(),
                    worktree_budget,
                ));
            }
            // Name only the terminal that is currently presented, not a saved
            // session whose process has no live terminal view.
            // The base a whole change set is measured from is a crumb of this
            // bar, not a control of the diff's own: it wears the crumb's button
            // and opens the bar's searchable menu, so opening it closes the
            // other crumbs the way opening one of them does.
            if let Some(id) = comparison_checkout.as_deref() {
                crumbs.push(crumb_separator(cx));
                crumbs.push(self.titlebar_origin_crumb(
                    window,
                    cx,
                    id,
                    item_label.as_deref(),
                    item_budget,
                    &item_glyph,
                ));
            } else if let Some(label) = item_label.as_deref() {
                crumbs.push(crumb_separator(cx));
                crumbs.push(self.titlebar_item_crumb(
                    window,
                    cx,
                    &checkout.id,
                    label,
                    item_budget,
                    &item_glyph,
                    document_is_active,
                ));
            }
        }
        let mut bar: Vec<AnyElement> = Vec::new();
        let mut start = div()
            .flex()
            .flex_none()
            .items_center()
            .w(px(leading))
            .child(panels_action);
        if dev {
            start = start.child(
                div()
                    .id("dev-profile")
                    .test_support()
                    .flex_none()
                    .w(px(badge_width - 6.))
                    .ml(px(6.))
                    .text_center()
                    .text_size(px(11.))
                    .text_color(roles.status.warning)
                    .bg(gpui_kit::component::Theme::global(cx).muted)
                    .rounded(px(4.))
                    .child("DEV")
                    .into_any_element(),
            );
        }
        bar.push(start.into_any_element());
        if !crumbs.is_empty() {
            bar.push(Self::titlebar_crumb_line(crumbs, share));
        }
        bar.push(
            div()
                .id("titlebar-drag-space")
                .test_support()
                .flex_1()
                .min_w(px(DRAG_MIN))
                .h_full()
                .into_any_element(),
        );
        bar.push(Self::titlebar_commands_action(window, labelled, cx));
        bar.push(Self::titlebar_settings_action(cx));
        let close = cx.weak_entity();
        TitleBar::new()
            .h(px(HEADER_HEIGHT))
            .bg(self.frame.material.panel(&roles))
            .border_b_1()
            .border_color(roles.border)
            .children(bar)
            // The window's own close control, for the window that draws its
            // own frame: without this the close would take the window down
            // without closing what is running in it. Only Linux draws that
            // control, and only when the window manager is not drawing the
            // frame itself.
            .on_close_window(move |_, _window, cx| {
                let _ = close.update_in(cx, |app, window, cx| app.request_window_close(window, cx));
            })
            .into_any_element()
    }

    fn titlebar_leading_width(&self, window: &Window, minimum: f32) -> f32 {
        let width = window.viewport_size().width.as_f32();
        if !cfg!(target_os = "macos")
            || self.frame.injected
            || !self.navigation.panels_visible
            || width < WIDE_WINDOW
        {
            return minimum;
        }
        // TitleBar reserves 80 px on macOS. Do not add its inset twice.
        let sidebar = self.navigation.sidebar_width;
        let inset = if window.is_fullscreen() {
            12.
        } else {
            MAC_CONTROLS
        };
        (sidebar - inset + INSET).clamp(minimum, width * 0.25)
    }

    fn titlebar_crumb_budgets(
        window: &Window,
        share: f32,
        repo: Option<&Repo>,
        worktree_label: Option<&str>,
        item_label: Option<&str>,
        item_glyph: &CrumbGlyph,
    ) -> (f32, f32, f32) {
        let workdir_glyph = crumb_glyph(Crumb::Workdir, None);
        let worktree_glyph = crumb_glyph(Crumb::Worktree, None);
        let mut repo_budget = repo
            .map(|repo| titlebar_crumb_width(window, &repo.name, &workdir_glyph))
            .unwrap_or(0.);
        let mut worktree_budget = worktree_label
            .map(|label| titlebar_crumb_width(window, label, &worktree_glyph))
            .unwrap_or(0.);
        let mut item_budget = item_label
            .map(|label| titlebar_crumb_width(window, label, item_glyph))
            .unwrap_or(0.);
        let crumb_count = usize::from(repo.is_some())
            + usize::from(worktree_label.is_some())
            + usize::from(item_label.is_some());
        let separators_width =
            crumb_count.saturating_sub(1) as f32 * (SEPARATOR_PX + 2. * CRUMB_GAP);
        let available = (share - separators_width).max(0.);
        let mut excess = (repo_budget + worktree_budget + item_budget - available).max(0.);
        if worktree_label.is_some() {
            shrink_titlebar_crumb(
                &mut worktree_budget,
                titlebar_crumb_min_width(&worktree_glyph),
                &mut excess,
            );
        }
        if item_label.is_some() {
            shrink_titlebar_crumb(
                &mut item_budget,
                titlebar_crumb_min_width(item_glyph),
                &mut excess,
            );
        }
        if repo.is_some() {
            shrink_titlebar_crumb(
                &mut repo_budget,
                titlebar_crumb_min_width(&workdir_glyph),
                &mut excess,
            );
        }
        (repo_budget, worktree_budget, item_budget)
    }

    fn titlebar_item_state(
        &self,
        comparison_checkout: Option<&str>,
    ) -> (bool, Option<String>, CrumbGlyph) {
        if let Some(id) = comparison_checkout {
            let label = self.diff_origin_label(id, &self.effective_origin(id));
            return (true, Some(label), crumb_glyph(Crumb::Origin, None));
        }

        let active = self.navigation.active_checkout.as_ref();
        let path = self
            .diff_pane
            .open_diff
            .as_ref()
            .filter(|(id, _)| Some(id) == active)
            .and_then(|(_, path)| path.as_deref())
            .or_else(|| {
                self.document_pane
                    .document_target
                    .as_ref()
                    .map(|(id, path)| (id, path.as_str()))
                    .or_else(|| {
                        self.document_pane
                            .open_document
                            .as_ref()
                            .map(|(id, preview)| (id, preview.path()))
                    })
                    .filter(|(id, _)| Some(*id) == active)
                    .map(|(_, path)| path)
            });
        if let Some(path) = path {
            let name = path.rsplit('/').next().unwrap_or(path);
            return (
                true,
                Some(path.to_owned()),
                crumb_glyph(Crumb::Item, Some(name)),
            );
        }

        let terminal = self
            .navigation
            .active_session
            .as_deref()
            .and_then(|id| self.navigation.session(id))
            .and_then(|session| self.session_presentation(session));
        match terminal {
            Some((label, program)) => (
                false,
                Some(label),
                program
                    .map(CrumbGlyph::Program)
                    .unwrap_or_else(|| crumb_glyph(Crumb::Item, None)),
            ),
            None => (false, None, crumb_glyph(Crumb::Item, None)),
        }
    }

    fn titlebar_workdir_crumb(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        repo: &Repo,
        budget: f32,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let view = cx.weak_entity();
        let workdir_glyph = crumb_glyph(Crumb::Workdir, None);
        // Every checkout this window has open, named the way the sidebar
        // names its rows, with the path behind the name as the words a
        // search matches on.
        let workdirs = Rc::new(if self.interaction.open_crumb == Some(Crumb::Workdir) {
            self.navigation
                .repos
                .iter()
                .flat_map(|repo| {
                    repo.checkouts.iter().map(move |checkout| CrumbRow {
                        label: checkout_title(repo, checkout),
                        hint: None,
                        tooltip: Some(checkout.path.clone()),
                        icon: if repo.kind == RepoKind::Git {
                            IconName::FolderGit2
                        } else {
                            IconName::Folder
                        },
                        keywords: vec![checkout.path.clone(), repo.root.clone()],
                        checked: self.navigation.active_checkout.as_deref()
                            == Some(checkout.id.as_str()),
                        disabled: checkout.is_missing
                            || self.navigation.archived.contains(&checkout.id),
                        target: CrumbTarget::Navigation(checkout.id.clone()),
                    })
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        });

        let workdir_state = titlebar_command_state(window, cx, "workdir");
        let workdir_focus = workdir_state.focus_handle(cx);
        titlebar_menu_popover(cx, "popover:repo-crumb")
            .open(self.interaction.open_crumb == Some(Crumb::Workdir))
            .on_open_change(crumb_opened(
                Crumb::Workdir,
                view.clone(),
                workdir_focus.clone(),
            ))
            .track_focus(&workdir_focus)
            .trigger(titlebar_crumb(
                window,
                "repo-crumb",
                &repo.name,
                budget,
                &workdir_glyph,
                roles.text,
                roles,
            ))
            .content({
                let rows = workdirs.clone();
                let state = workdir_state.clone();
                let menu = view.clone();
                let chooser = view.clone();
                move |_, _, cx| {
                    crumb_menu(
                        &state,
                        rows.clone(),
                        "Search workdirs…",
                        "This Window",
                        Some(Rc::new({
                            let chooser = chooser.clone();
                            move || {
                                let chooser = chooser.clone();
                                Button::new("workdir-open-directory")
                                    .ghost()
                                    .small()
                                    .label("Open directory")
                                    .icon(Icon::new(IconName::FolderPlus).size_4())
                                    .on_click(move |_, window, cx| {
                                        let _ = chooser.update(cx, |app, cx| {
                                            app.close_crumb_menu(cx);
                                            app.choose_directory(window, cx)
                                        });
                                    })
                            }
                        })),
                        menu.clone(),
                        cx,
                    )
                }
            })
            .into_any_element()
    }

    fn titlebar_worktree_crumb(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        repo: &Repo,
        label: Option<&str>,
        budget: f32,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let view = cx.weak_entity();
        let worktree_glyph = crumb_glyph(Crumb::Worktree, None);
        // The worktree is the one level only a Git repository has, and
        // its detached state is still a name worth showing.
        let worktrees = Rc::new(if self.interaction.open_crumb == Some(Crumb::Worktree) {
            repo.checkouts
                .iter()
                .map(|checkout| CrumbRow {
                    label: titlebar_worktree_title(repo, checkout),
                    hint: None,
                    tooltip: Some(checkout.path.clone()),
                    icon: if checkout.is_missing {
                        IconName::FolderX
                    } else if checkout.is_primary {
                        IconName::FolderGit2
                    } else {
                        IconName::GitBranch
                    },
                    keywords: vec![checkout.path.clone()],
                    checked: self.navigation.active_checkout.as_deref()
                        == Some(checkout.id.as_str()),
                    disabled: checkout.is_missing
                        || self.navigation.archived.contains(&checkout.id),
                    target: CrumbTarget::Navigation(checkout.id.clone()),
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        });
        // A worktree is added to the repository's root, wherever the
        // active workdir is, so the action names the repository.
        let dialog = view.clone();
        let repo_id = repo.id.clone();
        let worktree_state = titlebar_command_state(window, cx, "worktree");
        let worktree_focus = worktree_state.focus_handle(cx);
        titlebar_menu_popover(cx, "popover:worktree-crumb")
            .open(self.interaction.open_crumb == Some(Crumb::Worktree))
            .on_open_change(crumb_opened(
                Crumb::Worktree,
                view.clone(),
                worktree_focus.clone(),
            ))
            .track_focus(&worktree_focus)
            .trigger(titlebar_crumb(
                window,
                "worktree-crumb",
                label.unwrap_or("Detached"),
                budget,
                &worktree_glyph,
                sidebar_faint_ink(cx),
                roles,
            ))
            .content({
                let rows = worktrees.clone();
                let state = worktree_state.clone();
                let menu = view.clone();
                let repo_id = repo_id.clone();
                let dialog = dialog.clone();
                move |_, _, cx| {
                    crumb_menu(
                        &state,
                        rows.clone(),
                        "Search worktrees…",
                        "Worktrees",
                        Some(Rc::new({
                            let dialog = dialog.clone();
                            let repo_id = repo_id.clone();
                            move || {
                                let dialog = dialog.clone();
                                let repo_id = repo_id.clone();
                                Button::new("worktree-new")
                                    .ghost()
                                    .small()
                                    .label("New worktree")
                                    .icon(Icon::new(IconName::GitBranchPlus).size_4())
                                    .on_click(move |_, window, cx| {
                                        let _ = dialog.update(cx, |app, cx| {
                                            app.close_crumb_menu(cx);
                                            app.open_worktree_dialog(&repo_id, window, cx)
                                        });
                                    })
                            }
                        })),
                        menu.clone(),
                        cx,
                    )
                }
            })
            .into_any_element()
    }

    fn titlebar_origin_crumb(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        id: &str,
        label: Option<&str>,
        budget: f32,
        glyph: &CrumbGlyph,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let view = cx.weak_entity();
        let rows = Rc::new(if self.interaction.open_crumb == Some(Crumb::Origin) {
            let origin = self.effective_origin(id);
            self.diff_origin_choices(id)
                .into_iter()
                .map(|choice| CrumbRow {
                    label: choice.label.to_string(),
                    hint: None,
                    tooltip: None,
                    icon: match choice.origin {
                        DiffOrigin::WorkingTree => IconName::FileDiff,
                        // The index is what the next commit will hold, so
                        // the row wears the commit's own glyph.
                        DiffOrigin::Staged => IconName::GitCommitHorizontal,
                        _ => IconName::GitBranch,
                    },
                    keywords: vec![choice.label.to_string()],
                    checked: choice.origin == origin,
                    disabled: false,
                    target: CrumbTarget::Origin(choice.origin),
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        });
        let origin_state = titlebar_command_state(window, cx, "origin");
        let origin_focus = origin_state.focus_handle(cx);
        titlebar_menu_popover(cx, "popover:origin-crumb")
            .open(self.interaction.open_crumb == Some(Crumb::Origin))
            .on_open_change(crumb_opened(
                Crumb::Origin,
                view.clone(),
                origin_focus.clone(),
            ))
            .track_focus(&origin_focus)
            .trigger(titlebar_crumb(
                window,
                "origin-crumb",
                label.unwrap_or_default(),
                budget,
                glyph,
                roles.text,
                roles,
            ))
            .content({
                let rows = rows.clone();
                let state = origin_state.clone();
                let menu = view.clone();
                move |_, _, cx| {
                    crumb_menu(
                        &state,
                        rows.clone(),
                        "Search bases…",
                        "Compare with",
                        None,
                        menu.clone(),
                        cx,
                    )
                }
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn titlebar_item_crumb(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        checkout_id: &str,
        label: &str,
        budget: f32,
        glyph: &CrumbGlyph,
        document: bool,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let view = cx.weak_entity();
        // Documents still use this menu to return to a live terminal.
        // Do not build every session label on each terminal repaint.
        let rows = if self.interaction.open_crumb == Some(Crumb::Item) {
            self.session_rows(checkout_id)
        } else {
            Rc::new(Vec::new())
        };
        let session_state = titlebar_command_state(window, cx, "session");
        let session_focus = session_state.focus_handle(cx);
        let add = view.clone();
        let checkout_id = checkout_id.to_owned();
        titlebar_menu_popover(cx, "popover:item-crumb")
            .open(self.interaction.open_crumb == Some(Crumb::Item))
            .on_open_change(crumb_opened(
                Crumb::Item,
                view.clone(),
                session_focus.clone(),
            ))
            .track_focus(&session_focus)
            .trigger(titlebar_crumb(
                window,
                "item-crumb",
                label,
                budget,
                glyph,
                roles.text,
                roles,
            ))
            .content({
                let rows = rows.clone();
                let state = session_state.clone();
                let menu = view.clone();
                move |_, _, cx| {
                    crumb_menu(
                        &state,
                        rows.clone(),
                        "Search terminals, files and notes…",
                        "Open items",
                        if document {
                            None
                        } else {
                            Some(Rc::new({
                                let add = add.clone();
                                let checkout_id = checkout_id.clone();
                                move || {
                                    let add = add.clone();
                                    let checkout_id = checkout_id.clone();
                                    Button::new("item-new-terminal")
                                        .ghost()
                                        .small()
                                        .label("New terminal")
                                        .icon(Icon::new(IconName::Plus).size_4())
                                        .on_click(move |_, window, cx| {
                                            let _ = add.update(cx, |app, cx| {
                                                app.close_crumb_menu(cx);
                                                app.request_terminal(&checkout_id, window, cx);
                                            });
                                        })
                                }
                            }))
                        },
                        menu.clone(),
                        cx,
                    )
                }
            })
            .into_any_element()
    }

    fn titlebar_crumb_line(crumbs: Vec<AnyElement>, share: f32) -> AnyElement {
        // The line is held to the share: a name it cannot hold is given up
        // by the crumb that wears it rather than by the window.
        div()
            .flex()
            .items_center()
            .min_w_0()
            .max_w(px(share))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(CRUMB_GAP))
                    .children(crumbs),
            )
            .into_any_element()
    }

    fn titlebar_commands_action(
        window: &Window,
        labelled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shortcut = crate::app::COMMANDS_HINT;
        let roles = Roles::of(cx);
        Button::new("titlebar-commands")
            .ghost()
            .small()
            .compact()
            .h(px(CONTROL_HEIGHT))
            .mr(px(6.))
            .icon(IconName::Search)
            .when(labelled, |button| {
                button
                    .label("Commands")
                    .px(px(INSET))
                    .rounded(px(CONTROL_HEIGHT / 2.))
                    .border_1()
                    .border_color(roles.border_strong)
                    .bg(roles.surface_raised.opacity(0.72))
                    .children(shortcut_hint(
                        window,
                        "titlebar-commands-hint",
                        shortcut,
                        96.,
                        roles.text_muted,
                    ))
            })
            .accessibility_label("Open command palette")
            .resting_tooltip(format!("Commands — {shortcut}"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|app, _, window, cx| {
                if app.commands_available(window, cx) {
                    crate::command_palette::open(app, window, cx);
                }
            }))
            .into_any_element()
    }

    fn titlebar_settings_action(cx: &mut Context<Self>) -> AnyElement {
        let open_settings = cx.weak_entity();
        Button::new("settings")
            .ghost()
            .small()
            .compact()
            .w(px(CONTROL_HEIGHT))
            .h(px(CONTROL_HEIGHT))
            .mr(px(4.))
            .icon(IconName::Settings)
            .accessibility_label("Settings")
            .resting_tooltip("Settings")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                let _ = open_settings.update(cx, |app, cx| app.open_settings(window, cx));
            })
            .into_any_element()
    }

    fn titlebar_panels_action(
        &self,
        window: &Window,
        labelled: bool,
        cx: &mut Context<Self>,
    ) -> (Button, f32) {
        let expanded = self.all_panels_visible();
        let (icon, label) = if expanded {
            (IconName::PanelLeftClose, "Hide panels")
        } else {
            (IconName::PanelLeftOpen, "Show panels")
        };
        // Spend the missing sidebar's leading space on the way back. Closing
        // just Files leaves the sidebar and the path alignment intact.
        let restore_hint = cfg!(target_os = "macos") && labelled && !self.navigation.panels_visible;
        let width = if restore_hint { 144. } else { CONTROL_HEIGHT };
        let button = Button::new("toggle-panels")
            .ghost()
            .small()
            .compact()
            .h(px(CONTROL_HEIGHT))
            .w(px(width))
            .icon(icon)
            .when(restore_hint, |button| {
                button.label(label).children(shortcut_hint(
                    window,
                    "titlebar-panels-hint",
                    TOGGLE_PANELS_SHORTCUT,
                    32.,
                    Roles::of(cx).text_muted,
                ))
            })
            .aria_expanded(expanded)
            .accessibility_label(label)
            .resting_tooltip(format!("{label} — {TOGGLE_PANELS_SHORTCUT}"))
            // The bar moves the window from the press; a press on an action
            // is the action, not a drag that starts one.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|app, _, window, cx| app.toggle_panels(window, cx)));
        (button, width)
    }
}
