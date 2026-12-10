//! Search and run existing workspace commands in a window-local dialog.

use std::{cell::Cell, rc::Rc};

use gpui_kit::component::{
    command::{Command, CommandItem, CommandState},
    WindowExt,
};
use gpui_kit::{AppContext, Context, EntityId, Modifiers, ParentElement, Subscription, Window};

use crate::app::TerminalWindow;

pub(crate) struct OpenPalette {
    id: EntityId,
    _escape: Subscription,
}

#[derive(Clone, Copy)]
enum PaletteAction {
    Settings,
    TogglePanels,
    NewTerminal,
    FocusTerminal,
}

const ACTIONS: [(PaletteAction, &str); 4] = [
    (PaletteAction::Settings, "Settings"),
    (PaletteAction::TogglePanels, "Toggle panels"),
    (PaletteAction::NewTerminal, "New terminal"),
    (PaletteAction::FocusTerminal, "Focus terminal"),
];

fn new_terminal_checkout(app: &TerminalWindow) -> Option<&str> {
    if app.opening || app.closing || app.injected {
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
        || app.removing_checkouts.contains(checkout_id)
    {
        return None;
    }
    Some(checkout_id)
}

fn terminal_is_visible(app: &TerminalWindow) -> bool {
    if app.terminal().is_none() {
        return false;
    }
    let diff_is_visible = app.open_diff.as_ref().is_some_and(|(checkout_id, _)| {
        app.navigation.active_checkout.as_ref() == Some(checkout_id)
    });
    let document_checkout = app
        .document_target
        .as_ref()
        .map(|(checkout_id, _)| checkout_id)
        .or_else(|| {
            app.open_document
                .as_ref()
                .map(|(checkout_id, _)| checkout_id)
        });
    let document_is_visible = document_checkout
        .is_some_and(|checkout_id| app.navigation.active_checkout.as_ref() == Some(checkout_id));
    !diff_is_visible && !document_is_visible
}

fn available_actions(app: &TerminalWindow) -> Vec<(PaletteAction, &'static str)> {
    ACTIONS
        .iter()
        .copied()
        .filter(|(action, _)| match action {
            PaletteAction::Settings | PaletteAction::TogglePanels => true,
            PaletteAction::NewTerminal => new_terminal_checkout(app).is_some(),
            PaletteAction::FocusTerminal => terminal_is_visible(app),
        })
        .collect()
}

fn dismiss(
    app: &mut TerminalWindow,
    id: EntityId,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) -> bool {
    if !app
        .command_palette
        .as_ref()
        .is_some_and(|palette| palette.id == id)
    {
        return false;
    }
    app.command_palette = None;
    window.close_dialog(cx);
    true
}

pub(crate) fn open(
    app: &mut TerminalWindow,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let actions = Rc::new(available_actions(app));
    let state = cx.new(|cx| CommandState::new(window, cx));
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
    app.command_palette = Some(OpenPalette {
        id,
        _escape: escape,
    });

    let focus_search = Rc::new(Cell::new(true));
    window.open_dialog(cx, move |dialog, _, _| {
        let state = state.clone();
        let focus_search = focus_search.clone();
        let actions = actions.clone();
        let view = view.clone();
        let close_view = view.clone();
        dialog
            .title("Commands")
            .overlay_closable(false)
            .content(move |content, window, cx| {
                if focus_search.replace(false) {
                    let search = state.clone();
                    window.defer(cx, move |window, cx| {
                        search.update(cx, |state, cx| state.focus(window, cx));
                    });
                }
                let view = view.clone();
                let actions = actions.clone();
                content.child(
                    Command::new(&state)
                        .placeholder("Search commands…")
                        .bordered(false)
                        .items(
                            actions
                                .iter()
                                .map(|&(_, label)| CommandItem::new().label(label)),
                        )
                        .on_confirm(move |index, window, cx| {
                            let Some(&(action, _)) = actions.get(index.row) else {
                                return;
                            };
                            let _ = view.update(cx, |app, cx| {
                                let checkout = match action {
                                    PaletteAction::NewTerminal => {
                                        let Some(checkout) = new_terminal_checkout(app) else {
                                            return;
                                        };
                                        Some(checkout.to_owned())
                                    }
                                    PaletteAction::FocusTerminal if !terminal_is_visible(app) => {
                                        return;
                                    }
                                    _ => None,
                                };
                                if !dismiss(app, id, window, cx) {
                                    return;
                                }
                                match action {
                                    PaletteAction::Settings => app.open_settings(window, cx),
                                    PaletteAction::TogglePanels => app.toggle_panels(window, cx),
                                    PaletteAction::NewTerminal => {
                                        if let Some(checkout) = checkout {
                                            app.request_terminal(&checkout, window, cx);
                                        }
                                    }
                                    PaletteAction::FocusTerminal => {
                                        app.focus_terminal(window, cx);
                                        cx.notify();
                                    }
                                }
                            });
                        }),
                )
            })
            .on_close(move |_, _, cx| {
                let _ = close_view.update(cx, |app, _| {
                    if app
                        .command_palette
                        .as_ref()
                        .is_some_and(|palette| palette.id == id)
                    {
                        app.command_palette = None;
                    }
                });
            })
    });
}
