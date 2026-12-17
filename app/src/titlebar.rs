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
use crate::navigation::{checkout_title, foreground_program, ForegroundProgram};
use crate::sidebar::{foreground_program_icon, shortcut_hint};
use crate::theme::Roles;
use crate::tooltip::RestingTooltip;

#[cfg(target_os = "macos")]
const TOGGLE_PANELS_SHORTCUT: &str = "⌘/";
#[cfg(not(target_os = "macos"))]
const TOGGLE_PANELS_SHORTCUT: &str = "Ctrl+/";
fn crumb_separator(cx: &App) -> AnyElement {
    div()
        .font_family(UI_FONT_FAMILY)
        .text_size(px(14.))
        .line_height(px(18.))
        .text_color(sidebar_faint_ink(cx))
        .child("/")
        .into_any_element()
}

/// The glyph a crumb wears.
///
/// The worktree wears the one the sidebar gives the row it names, so the line reads as that panel
/// sideways instead of as a row of text. The workdir wears none: it is the name that is always
/// there, and a glyph on it would only repeat a word that never changes.
///
/// The item wears whatever it names. A terminal is the terminal's glyph, and a file is the file's
/// own icon, the same one its row wears in the file tree — which is Legacy's rule too, where the
/// glyph sits on the last step of the path because that step is the one naming the file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum CrumbGlyph {
    None,
    Named(IconName),
    Program(ForegroundProgram),
    File(String),
}

/// The glyph `crumb` wears, given the file `file` names when it names one.
pub(crate) fn crumb_glyph(crumb: Crumb, file: Option<&str>) -> CrumbGlyph {
    match crumb {
        Crumb::Workdir => CrumbGlyph::None,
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

/// The room a crumb holds its glyph in, and nothing else: what the glyph is decides what it draws,
/// not whether it is there.
impl CrumbGlyph {
    fn present(&self) -> bool {
        !matches!(self, CrumbGlyph::None)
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
    // Account for the button's inset and glyph before fitting the text.
    let icon_width = if glyph.present() { 20. } else { 0. };
    let fitted = fitted_name(window, label, (budget - 8. - icon_width).max(0.), 14.);
    let crumb = Button::new(id)
        .ghost()
        .small()
        // A ghost button draws its own box: the toolkit's small size and its
        // own padding. The crumb keeps the bar's line, so it says how tall it
        // is and how much room it takes around its name.
        .h(px(24.))
        .px(px(4.))
        .font_family(UI_FONT_FAMILY)
        .text_size(px(14.))
        .line_height(px(18.))
        // Held to its share, so a name the line cannot hold is clipped here
        // rather than pushing the actions at the far end out of the window.
        .max_w(px(budget))
        .text_color(color)
        .resting_tooltip(label.to_owned())
        .accessibility_label(label.to_owned());
    match glyph {
        CrumbGlyph::None => crumb.label(fitted),
        CrumbGlyph::Named(icon) => crumb.icon(Icon::new(*icon).size(px(12.))).label(fitted),
        CrumbGlyph::Program(program) => crumb.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(foreground_program_icon(*program, px(12.), color))
                .child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(fitted),
                ),
        ),
        // A file icon is a stack of layers rather than one glyph, and a button's own icon slot
        // holds exactly one element, so the crumb lays out its content here instead. The gap is
        // the one a Small button puts between its icon and its label, so a crumb wearing a file
        // and a crumb wearing a glyph hold their names the same distance from the glyph.
        CrumbGlyph::File(name) => crumb.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(file_icons::element(
                    format!("{id}-icon"),
                    name,
                    false,
                    px(12.),
                    &roles,
                ))
                .child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(fitted),
                ),
        ),
    }
}

fn titlebar_crumb_width(window: &Window, label: &str, glyph: &CrumbGlyph) -> f32 {
    8. + sidebar_text_width(window, label, 14.).as_f32() + if glyph.present() { 20. } else { 0. }
}

fn titlebar_crumb_min_width(glyph: &CrumbGlyph) -> f32 {
    16. + if glyph.present() { 20. } else { 0. }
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
                            roles.surface_raised
                        })
                        .bg(if selected && !disabled {
                            roles.selected
                        } else {
                            roles.surface_raised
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
        .bg(roles.surface_raised)
        .text_color(roles.text)
        .group(CommandGroup::new().label(group).items(items));
    menu = match action {
        Some(action) => menu.footer(move |_, _, _| {
            div()
                .w_full()
                .px(px(4.))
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
    /// Searchable choices of live sessions in the active checkout.
    fn session_rows(&self, checkout_id: &str) -> Rc<Vec<CrumbRow>> {
        Rc::new(
            self.navigation
                .checkout(checkout_id)
                .into_iter()
                .flat_map(|checkout| &checkout.sessions)
                .filter(|session| self.terminals_state.terminals.contains_key(&session.id))
                .map(|session| CrumbRow {
                    label: self.session_label(session),
                    hint: None,
                    tooltip: None,
                    icon: IconName::SquareTerminal,
                    keywords: vec![session.name.clone()],
                    checked: self.navigation.active_session.as_deref() == Some(session.id.as_str()),
                    disabled: false,
                    target: CrumbTarget::Navigation(session.id.clone()),
                })
                .collect(),
        )
    }

    /// What a crumb menu does with the row it was opened on.
    ///
    /// The one path every crumb selection takes, so the header, the sidebar and
    /// the terminal cannot answer the same choice three different ways.
    fn select_crumb_row(
        &mut self,
        target: CrumbTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            // A session or a checkout is a navigation, so it asks about a draft first.
            CrumbTarget::Navigation(id) => self.select_crumb_target(&id, window, cx),
            // An origin is not a move: it asks for the change set to be read again.
            CrumbTarget::Origin(origin) => {
                self.close_crumb_menu(cx);
                self.set_diff_origin(origin, cx);
            }
        }
    }

    /// The name of the open crumb goes back to nothing, so no menu is left
    /// standing over what was chosen.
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
        if !self.navigation.select_session(target) && !self.navigation.select_checkout(target) {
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
        // Keep the breadcrumb line within the reference's 70% cap; each crumb
        // gets its measured content width, and the branch gives up space first.
        let dev = muster_core::profile::Profile::active() == muster_core::profile::Profile::Dev;
        // The badge takes space from the crumbs, never from the drag strip.
        let badge_width = if dev { 42. } else { 0. };
        let share = (Self::titlebar_crumb_share(window) - badge_width).max(0.);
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
                if !document_is_active {
                    crumbs.push(crumb_separator(cx));
                }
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
        if dev {
            bar.push(
                div()
                    .id("dev-profile")
                    .test_support()
                    .flex_none()
                    .w(px(badge_width - 6.))
                    .mr(px(6.))
                    .text_center()
                    .text_size(px(11.))
                    .text_color(roles.status.warning)
                    .bg(roles.surface_raised)
                    .rounded(px(4.))
                    .child("DEV")
                    .into_any_element(),
            );
        }
        if !crumbs.is_empty() {
            bar.push(Self::titlebar_crumb_line(crumbs, share));
        }
        // The room between the line and the actions is the window's to drag.
        bar.push(div().flex_1().min_w(px(8.)).into_any_element());
        bar.push(Self::titlebar_commands_action(window, cx));
        bar.push(Self::titlebar_settings_action(cx));
        bar.push(self.titlebar_panels_action(cx));
        let close = cx.weak_entity();
        TitleBar::new()
            .h(px(32.))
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

    fn titlebar_crumb_share(window: &Window) -> f32 {
        (window.viewport_size().width.as_f32() * 0.7).max(0.)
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
        let separators_width = if crumb_count > 1 {
            (crumb_count - 1) as f32 * (sidebar_text_width(window, "/", 14.).as_f32() + 12.)
        } else {
            0.
        };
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
        let document_path = self
            .document_pane
            .document_target
            .as_ref()
            .map(|(id, path)| (id, path.as_str()))
            .or_else(|| {
                self.document_pane
                    .open_document
                    .as_ref()
                    .map(|(id, preview)| (id, preview.path()))
            });
        let document_checkout = document_path.map(|(checkout, _)| checkout.as_str());
        let diff_label = self
            .diff_pane
            .open_diff
            .as_ref()
            .filter(|(id, _)| Some(id) == self.navigation.active_checkout.as_ref())
            .and_then(|(_, path)| path.clone());
        let document_is_active = comparison_checkout.is_some()
            || diff_label.is_some()
            || document_checkout
                .is_some_and(|id| Some(id) == self.navigation.active_checkout.as_deref());
        let item_label = if let Some(id) = comparison_checkout {
            let origin = self.effective_origin(id);
            self.diff_origin_choices(id)
                .into_iter()
                .find(|choice| choice.origin == origin)
                .map(|choice| choice.label.to_string())
        } else if document_is_active {
            diff_label.or_else(|| document_path.map(|(_, path)| path.to_owned()))
        } else {
            self.terminal()
                .and(self.navigation.active_session.as_deref())
                .and_then(|id| self.navigation.session(id))
                .map(|session| self.session_label(session))
        };
        // A document or a single file's diff is named by its path, and the crumb wears that file's
        // own icon. The icon resolves from the name alone, so it takes the last segment: the whole
        // path would find no rule. A whole change set names no file at all.
        let item_file = self
            .diff_pane
            .open_diff
            .as_ref()
            .filter(|(id, _)| Some(id) == self.navigation.active_checkout.as_ref())
            .and_then(|(_, path)| path.as_deref())
            .or_else(|| {
                document_checkout
                    .filter(|id| Some(*id) == self.navigation.active_checkout.as_deref())
                    .and(document_path)
                    .map(|(_, path)| path)
            })
            .map(|path| path.rsplit('/').next().unwrap_or(path).to_owned());
        let item_program = if item_file.is_none() && !document_is_active {
            self.navigation
                .active_session
                .as_deref()
                .and_then(|id| self.terminals_state.terminals.get(id))
                .and_then(|terminal| {
                    let status = terminal.shell.session.status();
                    foreground_program(status.foreground.app.as_deref())
                })
        } else {
            None
        };
        let item_glyph = if comparison_checkout.is_some() {
            crumb_glyph(Crumb::Origin, None)
        } else {
            item_file
                .as_deref()
                .map(|file| CrumbGlyph::File(file.to_owned()))
                .or_else(|| item_program.map(CrumbGlyph::Program))
                .unwrap_or_else(|| crumb_glyph(Crumb::Item, None))
        };
        (document_is_active, item_label, item_glyph)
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
        let workdirs = Rc::new(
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
                .collect::<Vec<_>>(),
        );
        // The workdir wears no glyph: it is the name that is always there,
        // and one would only repeat a word that never changes.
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
        let worktrees = Rc::new(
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
                .collect::<Vec<_>>(),
        );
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
        let origin = self.effective_origin(id);
        let rows = Rc::new(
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
                .collect::<Vec<_>>(),
        );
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
                sidebar_faint_ink(cx),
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
        let rows = if document {
            Rc::new(Vec::new())
        } else {
            self.session_rows(checkout_id)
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
                sidebar_faint_ink(cx),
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
                        "Search terminals…",
                        "Terminals",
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
                    .gap(px(6.))
                    .children(crumbs),
            )
            .into_any_element()
    }

    fn titlebar_commands_action(window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let shortcut = crate::app::COMMANDS_HINT;
        let roles = Roles::of(cx);
        // Reserve the crumb line, window controls, drag strip and labelled actions
        // before allocating a gap and the platform-specific shortcut.
        const LABEL_ROOM: f32 = 340.;
        let room = window.viewport_size().width.as_f32() - Self::titlebar_crumb_share(window);
        Button::new("titlebar-commands")
            .ghost()
            .small()
            .compact()
            .mr(px(4.))
            .icon(IconName::Search)
            .when(room >= LABEL_ROOM, |button| button.label("Commands"))
            .children(shortcut_hint(
                window,
                "titlebar-commands-hint",
                shortcut,
                room - LABEL_ROOM - 8.,
                roles.text_muted,
            ))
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

    fn titlebar_panels_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let (panels_icon, panels_label) = if self.all_panels_visible() {
            (IconName::PanelLeftClose, "Hide side panels")
        } else {
            (IconName::PanelLeftOpen, "Show side panels")
        };
        Button::new("toggle-panels")
            .ghost()
            .small()
            .compact()
            .icon(panels_icon)
            .accessibility_label(panels_label)
            .resting_tooltip(format!("{panels_label} — {TOGGLE_PANELS_SHORTCUT}"))
            // The bar moves the window from the press; a press on an action
            // is the action, not a drag that starts one.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|app, _, window, cx| app.toggle_panels(window, cx)))
            .into_any_element()
    }
}
