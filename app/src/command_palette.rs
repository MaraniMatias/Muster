//! Search and run existing workspace commands in a window-local dialog.

use std::{cell::Cell, rc::Rc};

use gpui_kit::component::{
    button::ButtonVariant,
    command::{Command, CommandItem, CommandState},
    dialog::Dialog,
    WindowExt,
};
use gpui_kit::{
    canvas, div, prelude::FluentBuilder, px, rems, AnyElement, App, AppContext, Context, Entity,
    EntityId, InteractiveElement, IntoElement, Modifiers, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
};

use crate::app::TerminalWindow;
use crate::theme::{
    compact::{INSET, ROW_HEIGHT, ROW_TEXT_PX},
    Roles,
};

mod files;
mod sessions;

pub(crate) struct OpenPalette {
    id: EntityId,
    _escape: Subscription,
    scan: Option<files::Scan>,
    sessions: Option<gpui_kit::WeakEntity<sessions::Picker>>,
}

impl OpenPalette {
    pub(crate) fn refresh_sessions<'a>(
        &self,
        status: impl Fn(&str) -> Option<&'a crate::terminal::SessionStatus>,
        cx: &mut App,
    ) {
        if let Some(picker) = &self.sessions {
            let _ = picker.update(cx, |picker, cx| picker.refresh_badges(status, cx));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaletteAction {
    Settings,
    TogglePanels,
    NewTerminal,
    FocusTerminal,
    SwitchSession,
    FindFiles,
    OpenDirectory,
    OpenChanges,
    NewWorktree,
    CloseTerminal,
    ExportReview,
    DiscardReviewDraft,
}

const ACTIONS: &[(PaletteAction, &str)] = &[
    (PaletteAction::Settings, "Settings"),
    (PaletteAction::TogglePanels, "Toggle panels"),
    (PaletteAction::NewTerminal, "New terminal"),
    (PaletteAction::FocusTerminal, "Focus terminal"),
    (PaletteAction::SwitchSession, "Switch session…"),
    (PaletteAction::FindFiles, "Find files…"),
    (PaletteAction::OpenDirectory, "Open directory…"),
    (PaletteAction::OpenChanges, "Open all changes"),
    (PaletteAction::NewWorktree, "New worktree…"),
    (PaletteAction::CloseTerminal, "Close terminal"),
    (PaletteAction::ExportReview, "Export review as Markdown"),
    (PaletteAction::DiscardReviewDraft, "Discard review draft…"),
];

fn new_terminal_checkout(app: &TerminalWindow) -> Option<&str> {
    if app.interaction.opening || app.interaction.closing || app.frame.injected {
        return None;
    }
    let checkout_id = app
        .navigation
        .active_checkout
        .as_deref()
        .or(app.navigation.home.as_deref())?;
    let checkout = app.navigation.checkout(checkout_id)?;
    if checkout.is_missing
        || app.navigation.archived.contains(checkout_id)
        || app.interaction.removing_checkouts.contains(checkout_id)
    {
        return None;
    }
    Some(checkout_id)
}

fn terminal_is_visible(app: &TerminalWindow) -> bool {
    if app.terminal().is_none() {
        return false;
    }
    let diff_is_visible = app
        .diff_pane
        .open_diff
        .as_ref()
        .is_some_and(|(checkout_id, _)| {
            app.navigation.active_checkout.as_ref() == Some(checkout_id)
        });
    let document_checkout = app
        .document_pane
        .document_target
        .as_ref()
        .map(|(checkout_id, _)| checkout_id)
        .or_else(|| {
            app.document_pane
                .open_document
                .as_ref()
                .map(|(checkout_id, _)| checkout_id)
        });
    let document_is_visible = document_checkout
        .is_some_and(|checkout_id| app.navigation.active_checkout.as_ref() == Some(checkout_id));
    !diff_is_visible && !document_is_visible
}

impl PaletteAction {
    /// Keep these in sync with app::shortcut. Leave unbound actions blank.
    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::OpenDirectory => Some(crate::app::OPEN_DIRECTORY_HINT),
            Self::OpenChanges => Some(crate::app::ALL_CHANGES_HINT),
            Self::NewTerminal => Some(crate::app::NEW_TERMINAL_HINT),
            Self::TogglePanels => Some(crate::app::TOGGLE_PANELS_HINT),
            Self::FocusTerminal => Some(crate::app::FOCUS_TERMINAL_HINT),
            Self::NewWorktree => Some(crate::app::NEW_WORKTREE_HINT),
            Self::Settings
            | Self::FindFiles
            | Self::SwitchSession
            | Self::CloseTerminal
            | Self::ExportReview
            | Self::DiscardReviewDraft => None,
        }
    }

    // Bind contextual commands to the item shown when the palette opened.
    // A terminal can exit or the active checkout can change while searching.
    pub(crate) fn target(self, app: &TerminalWindow) -> Option<&str> {
        if app.interaction.opening || app.interaction.closing {
            return None;
        }
        let git_source = || {
            files::active_source(app)
                .filter(|(repo, _)| repo.kind == muster_core::workspace::RepoKind::Git)
        };
        match self {
            Self::Settings | Self::TogglePanels => Some(""),
            Self::OpenDirectory => (!app.frame.injected).then_some(""),
            Self::NewTerminal => new_terminal_checkout(app),
            Self::FocusTerminal | Self::CloseTerminal => {
                let id = app.navigation.active_session.as_deref()?;
                if self == Self::CloseTerminal
                    && (app.frame.injected || app.interaction.closing_sessions.contains(id))
                {
                    return None;
                }
                terminal_is_visible(app).then_some(id)
            }
            Self::SwitchSession => sessions::available(app).then_some(""),
            Self::FindFiles => Some(&files::active_source(app)?.1.id),
            Self::OpenChanges => Some(&git_source()?.1.id),
            Self::NewWorktree => {
                let (repo, _) = git_source()?;
                repo.checkouts
                    .iter()
                    .any(|c| c.is_primary && !c.is_missing)
                    .then_some(&repo.id)
            }
            // The window keeps one draft even if Git no longer lists its file or checkout.
            Self::DiscardReviewDraft => Some(&app.review.composer.as_ref()?.checkout_id),
            Self::ExportReview => {
                let (_, checkout) = git_source()?;
                let review = &app.review;
                if app.diff_pane.open_diff.as_ref()?.0 != checkout.id
                    || review.output_busy()
                    || review.notes_for(&checkout.id, None) == 0
                {
                    return None;
                }
                Some(&checkout.id)
            }
        }
    }

    fn run(
        self,
        app: &mut TerminalWindow,
        target: &str,
        window: &mut Window,
        cx: &mut Context<TerminalWindow>,
    ) {
        match self {
            Self::Settings => app.open_settings(window, cx),
            Self::TogglePanels => app.toggle_panels(window, cx),
            Self::NewTerminal => app.request_terminal(target, window, cx),
            Self::FocusTerminal => {
                app.focus_terminal(window, cx);
                cx.notify();
            }
            Self::SwitchSession => sessions::open(app, window, cx),
            Self::FindFiles => {
                if let Some((repo, checkout)) = files::active_source(app) {
                    files::open(app, repo.clone(), checkout.clone(), window, cx);
                }
            }
            Self::OpenDirectory => app.choose_directory(window, cx),
            Self::OpenChanges => app.request_open_changes(target, None, window, cx),
            Self::NewWorktree => app.open_worktree_dialog(target, window, cx),
            Self::CloseTerminal => app.request_close_terminal(target, window, cx),
            Self::ExportReview => app.export_review(window, cx),
            Self::DiscardReviewDraft => confirm_discard_review_draft(app, target, window, cx),
        }
    }

    pub(crate) fn run_shortcut(
        self,
        app: &mut TerminalWindow,
        window: &mut Window,
        cx: &mut Context<TerminalWindow>,
    ) -> bool {
        let Some(target) = self.target(app).map(str::to_owned) else {
            return false;
        };
        self.run(app, &target, window, cx);
        true
    }
}

fn confirm_discard_review_draft(
    app: &TerminalWindow,
    checkout: &str,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let Some(draft) = app.review.draft_in(checkout) else {
        return;
    };
    let editor = draft.input.entity_id();
    let text = draft.input.read(cx).value();
    let span = draft.span();
    let suggestion = draft.suggestion;
    let view = cx.weak_entity();
    crate::confirmation::ask(
        window,
        cx,
        format!("Discard the review draft for “{}”?", draft.path),
        "Unsaved changes to this draft will be lost. Saved notes will stay unchanged.",
        &[
            ("Cancel", ButtonVariant::Default),
            ("Discard draft", ButtonVariant::Danger),
        ],
        move |choice, _, cx| {
            if choice == 1 {
                let _ = view.update(cx, |app, cx| {
                    if app.review.composer.as_ref().is_some_and(|draft| {
                        draft.input.entity_id() == editor
                            && draft.input.read(cx).value() == text
                            && draft.span() == span
                            && draft.suggestion == suggestion
                    }) {
                        app.cancel_review_note(cx);
                    } else {
                        app.push_error("The review draft changed. Nothing was discarded.", cx);
                    }
                });
            }
        },
    );
}

fn is_current(app: &TerminalWindow, id: EntityId) -> bool {
    app.dialogs
        .command_palette
        .as_ref()
        .is_some_and(|palette| palette.id == id)
}

fn dismiss(
    app: &mut TerminalWindow,
    id: EntityId,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) -> bool {
    if !is_current(app, id) {
        return false;
    }
    app.dialogs.command_palette = None;
    window.close_dialog(cx);
    true
}

pub(crate) fn open(
    app: &mut TerminalWindow,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let actions = Rc::new(
        ACTIONS
            .iter()
            .filter_map(|&(action, label)| Some((action, label, action.target(app)?.to_owned())))
            .collect::<Vec<_>>(),
    );
    let state = cx.new(|cx| CommandState::new(window, cx));
    let id = state.entity_id();
    let view = cx.weak_entity();
    open_search_dialog(
        app,
        window,
        cx,
        state,
        |dialog, cx| compact_dialog(dialog, cx, "Commands"),
        move |state, window, _| {
            let view = view.clone();
            let actions = actions.clone();
            let items = actions
                .iter()
                .enumerate()
                .map(|(index, (action, label, _))| {
                    let state = state.downgrade();
                    let label = *label;
                    let hint = action.shortcut();
                    compact_result(label.into(), move |cx| {
                        let roles = Roles::of(cx);
                        // Read the filtered selection at paint time. Keyboard
                        // and pointer changes do not rebuild the parent dialog.
                        let Some(state) = state.upgrade() else {
                            return div().into_any_element();
                        };
                        let state = state.read(cx);
                        let selected = state.selected_index().is_some_and(|row| row.row == index);
                        let query = state.query(cx);
                        div()
                            .id(format!("command-result-{index}"))
                            .test_support()
                            .size_full()
                            .flex()
                            .items_center()
                            .px(px(INSET))
                            .gap_2()
                            .rounded(px(crate::theme::compact::CONTROL_RADIUS))
                            .aria_selected(selected)
                            .when(selected, |row| row.bg(roles.selected))
                            .child(
                                gpui_kit::component::label::Label::new(label)
                                    .highlights(query)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(roles.text),
                            )
                            .when_some(hint, |row, hint| {
                                row.child(
                                    div()
                                        .text_size(px(12.))
                                        .flex_none()
                                        .text_color(roles.text_muted)
                                        .child(hint),
                                )
                            })
                            .into_any_element()
                    })
                });
            Command::new(state)
                .aria_label("Commands")
                // Command's virtual list adds a quarter rem at each end.
                .max_h(px(10. * ROW_HEIGHT) + rems(0.5).to_pixels(window.rem_size()))
                .bordered(false)
                .placeholder("Search commands…")
                .items(items)
                .empty(|_, _, cx| {
                    div()
                        .id("commands-empty")
                        .test_support()
                        .p_3()
                        .text_color(Roles::of(cx).text_muted)
                        .child("No matching commands.")
                })
                .footer(|state, _, cx| {
                    picker_footer(
                        "commands-footer",
                        "Run command",
                        state.matched_count() > 0,
                        cx,
                    )
                })
                .on_confirm(move |index, window, cx| {
                    let Some((action, _, target)) = actions.get(index.row) else {
                        return;
                    };
                    let _ = view.update(cx, |app, cx| {
                        if action.target(app) == Some(target.as_str())
                            && dismiss(app, id, window, cx)
                        {
                            action.run(app, target, window, cx);
                        }
                    });
                })
        },
    );
}

/// Same keyboard vocabulary and spacing for each searchable list.
fn picker_footer(
    id: &'static str,
    action: &'static str,
    has_matches: bool,
    cx: &App,
) -> AnyElement {
    let roles = Roles::of(cx);
    div()
        .id(id)
        .test_support()
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .px_3()
        .h(px(crate::theme::compact::HEADER_HEIGHT))
        .border_t_1()
        .border_color(roles.border)
        .text_size(px(12.))
        .text_color(roles.text_muted)
        .when(has_matches, |row| row.child("↑ ↓  Navigate"))
        .child("Esc  Cancel")
        .when(has_matches, |row| {
            row.child(div().flex_1()).child(
                div()
                    .text_color(roles.text)
                    .child(format!("Enter  {action}")),
            )
        })
        .into_any_element()
}

fn compact_dialog(dialog: Dialog, cx: &App, title: &'static str) -> Dialog {
    let roles = Roles::of(cx);
    dialog
        .w(px(528.))
        .p(px(INSET))
        .bg(roles.surface_raised)
        .border_color(roles.border_strong)
        .title(div().px(px(INSET)).text_size(px(ROW_TEXT_PX)).child(title))
}

/// Command measures all matches. Only build rich content for the slots
/// prepainted by its virtual list. Keep one 26 px hit area per result.
fn compact_result(
    label: SharedString,
    render: impl Fn(&App) -> AnyElement + 'static,
) -> CommandItem {
    let render = Rc::new(render);
    CommandItem::new().label(label).child(move |_, _| {
        let render = render.clone();
        canvas(
            move |bounds, window, cx| {
                let mut row = render(cx);
                row.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                row
            },
            |_, mut row, window, cx| row.paint(window, cx),
        )
        .flex_1()
        .h(px(ROW_HEIGHT))
        // Cancel Command's px_2 / py_1p5 around the custom content.
        .mx(rems(-0.5))
        .my(rems(-0.375))
    })
}

fn open_search_dialog<C: IntoElement + 'static>(
    app: &mut TerminalWindow,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
    state: Entity<CommandState>,
    configure: impl Fn(Dialog, &App) -> Dialog + 'static,
    command: impl Fn(&Entity<CommandState>, &mut Window, &mut App) -> C + 'static,
) {
    let id = state.entity_id();
    let handle = window.window_handle();
    let view = cx.weak_entity();
    let escape_view = view.clone();
    // Command binds Escape to clear its query before raw key listeners see it.
    // While this palette is open, plain Escape dismisses it in one press.
    let escape = cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() == handle
            && event.keystroke.key == "escape"
            && event.keystroke.modifiers == Modifiers::default()
        {
            let _ = escape_view.update(cx, |app, cx| {
                if dismiss(app, id, window, cx) {
                    cx.stop_propagation();
                }
            });
        }
    });
    app.dialogs.command_palette = Some(OpenPalette {
        id,
        _escape: escape,
        scan: None,
        sessions: None,
    });

    let command = Rc::new(command);
    let focus_search = Rc::new(Cell::new(Some(view.clone())));
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = state.clone();
        let focus_search = focus_search.clone();
        let command = command.clone();
        let close_view = view.clone();
        configure(dialog, cx)
            .overlay_closable(false)
            .content(move |content, window, cx| {
                if let Some(owner) = focus_search.take() {
                    let search = state.clone();
                    window.defer(cx, move |window, cx| {
                        // Escape can dismiss the dialog during its first frame.
                        if owner
                            .upgrade()
                            .is_some_and(|view| is_current(view.read(cx), id))
                        {
                            search.update(cx, |state, cx| state.focus(window, cx));
                        }
                    });
                }
                content.child(command(&state, window, cx))
            })
            .on_close(move |_, _, cx| {
                let _ = close_view.update(cx, |app, _| {
                    if is_current(app, id) {
                        app.dialogs.command_palette = None;
                    }
                });
            })
    });
}
