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
}

const ACTIONS: [(PaletteAction, &str); 2] = [
    (PaletteAction::Settings, "Settings"),
    (PaletteAction::TogglePanels, "Toggle panels"),
];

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
                content.child(
                    Command::new(&state)
                        .placeholder("Search commands…")
                        .bordered(false)
                        .items(ACTIONS.map(|(_, label)| CommandItem::new().label(label)))
                        .on_confirm(move |index, window, cx| {
                            let Some(&(action, _)) = ACTIONS.get(index.row) else {
                                return;
                            };
                            let _ = view.update(cx, |app, cx| {
                                if dismiss(app, id, window, cx) {
                                    match action {
                                        PaletteAction::Settings => app.open_settings(window, cx),
                                        PaletteAction::TogglePanels => {
                                            app.toggle_panels(window, cx)
                                        }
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
