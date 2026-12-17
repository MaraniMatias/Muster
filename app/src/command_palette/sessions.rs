//! Window-local session search. Display order is never an activation target.
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::{
    div, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
};
use muster_core::workspace::{Checkout, Repo, Session};

use super::{dismiss, open_search_dialog};
use crate::app::{LiveTerminal, TerminalWindow};
use crate::navigation::{checkout_title, session_title};
use crate::sidebar::pi_badge;
use crate::terminal::{SessionStatus, ShellState};
use crate::theme::Roles;

fn candidates(app: &TerminalWindow) -> impl Iterator<Item = (&Repo, &Checkout, &Session)> {
    app.navigation.repos.iter().flat_map(move |repo| {
        repo.checkouts
            .iter()
            .filter(move |checkout| {
                !checkout.is_missing
                    && !app.navigation.archived.contains(&checkout.id)
                    && !app.interaction.removing_checkouts.contains(&checkout.id)
            })
            .flat_map(move |checkout| {
                checkout
                    .sessions
                    .iter()
                    .filter(move |session| session.checkout_id == checkout.id)
                    .map(move |session| (repo, checkout, session))
            })
    })
}

fn live<'a>(
    app: &'a TerminalWindow,
    session: &Session,
) -> Option<(&'a LiveTerminal, SessionStatus)> {
    let terminal = app.terminals_state.terminals.get(&session.id)?;
    if terminal.checkout_id != session.checkout_id
        || app.interaction.closing_sessions.contains(&session.id)
    {
        return None;
    }
    let status = terminal.shell.session.status();
    (!matches!(status.shell, ShellState::Exited { .. })).then_some((terminal, status))
}

pub(super) fn available(app: &TerminalWindow) -> bool {
    candidates(app).any(|(_, _, session)| live(app, session).is_some())
}

#[derive(Clone)]
struct Target {
    repo: String,
    checkout: String,
    session: String,
}

impl Target {
    fn activate(
        &self,
        app: &mut TerminalWindow,
        window: &mut Window,
        cx: &mut Context<TerminalWindow>,
    ) {
        if self.validate(app, cx) {
            app.select_session_after_document_decision(&self.session, window, cx);
        }
    }

    fn validate(&self, app: &mut TerminalWindow, cx: &mut Context<TerminalWindow>) -> bool {
        let valid = !app.interaction.closing
            && candidates(app).any(|(repo, checkout, session)| {
                repo.id == self.repo
                    && checkout.id == self.checkout
                    && session.id == self.session
                    && live(app, session).is_some()
            });
        if !valid {
            app.push_error("That session is no longer available.", cx);
        }
        valid
    }
}

struct Row {
    target: Target,
    label: SharedString,
    // Do not search the ordinal, Pi state or current marker.
    names: [String; 3],
}

impl Row {
    fn new(
        target: Target,
        ordinal: usize,
        [name, repo, branch]: [&str; 3],
        badge: Option<&str>,
        current: bool,
    ) -> Self {
        let mut label = format!("{ordinal}   {name}");
        if let Some(badge) = badge {
            label.push_str("   ·   ");
            label.push_str(badge);
        }
        if current {
            label.push_str("   ·   Current");
        }
        label.push_str("   ·   ");
        label.push_str(repo);
        if repo != branch {
            label.push_str(" / ");
            label.push_str(branch);
        }
        Self {
            target,
            label: label.into(),
            names: [name, repo, branch].map(str::to_lowercase),
        }
    }
}

fn matching(rows: &[Row], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..rows.len()).collect();
    }
    let tokens: Vec<_> = query.split_whitespace().collect();
    // Stable buckets preserve workspace order without sorting or cloning rows.
    let mut exact = Vec::new();
    let mut token_match = Vec::new();
    let mut prefix = Vec::new();
    let mut other = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if !tokens
            .iter()
            .all(|token| row.names.iter().any(|name| name.contains(token)))
        {
            continue;
        }
        let name = &row.names[0];
        if *name == query {
            exact.push(index);
        } else if tokens.contains(&name.as_str()) {
            token_match.push(index);
        } else if tokens.iter().any(|token| name.starts_with(token)) {
            prefix.push(index);
        } else {
            other.push(index);
        }
    }
    exact.extend(token_match);
    exact.extend(prefix);
    exact.extend(other);
    exact
}

type Confirm = dyn Fn(Target, &mut Window, &mut App);

struct Picker {
    state: Entity<CommandState>,
    rows: Vec<Row>,
    query: SharedString,
    matches: Vec<usize>,
    confirm: Box<Confirm>,
}

impl Picker {
    fn new(state: Entity<CommandState>, rows: Vec<Row>, confirm: Box<Confirm>) -> Self {
        Self {
            state,
            matches: (0..rows.len()).collect(),
            rows,
            query: SharedString::default(),
            confirm,
        }
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = cx.weak_entity();
        let confirm = search.clone();
        let presented = self.query.clone();
        Command::new(&self.state)
            .placeholder("Search terminals or worktrees…")
            .bordered(false)
            .filterable(false)
            .items(
                self.matches
                    .iter()
                    .map(|&index| CommandItem::new().label(self.rows[index].label.clone())),
            )
            .empty(|_, _, cx| {
                const MESSAGE: &str = "No matching sessions.";
                div()
                    .id("session-search-empty")
                    .test_support()
                    .aria_label(MESSAGE)
                    .p_3()
                    .text_sm()
                    .text_color(Roles::of(cx).text_muted)
                    .child(MESSAGE)
            })
            .footer(|state, _, cx| {
                let hint = if state.matched_count() == 0 {
                    "Esc  Cancel"
                } else {
                    "↑ ↓  Navigate     Enter  Switch session     Esc  Cancel"
                };
                div()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .text_color(Roles::of(cx).text_muted)
                    .child(hint)
            })
            .on_query(move |_, _, cx| {
                let _ = search.update(cx, |picker, cx| {
                    let query = picker.state.read(cx).query(cx);
                    if picker.query != query {
                        picker.matches = matching(&picker.rows, &query);
                        picker.query = query;
                        cx.notify();
                    }
                });
            })
            .on_confirm(move |index, window, cx| {
                let _ = confirm.update(cx, |picker, cx| {
                    // Both callbacks are deferred. A newer query must not inherit this index.
                    if picker.query != presented || picker.state.read(cx).query(cx) != presented {
                        return;
                    }
                    if let Some(&row) = picker.matches.get(index.row) {
                        (picker.confirm)(picker.rows[row].target.clone(), window, cx);
                    }
                });
            })
    }
}

pub(super) fn open(
    app: &mut TerminalWindow,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let mut rows = Vec::new();
    for (repo, checkout, session) in candidates(app) {
        let Some((terminal, status)) = live(app, session) else {
            continue;
        };
        let name = session_title(
            &session.name,
            status.foreground.app.as_deref(),
            terminal.shell.session.title().as_deref(),
        );
        rows.push(Row::new(
            Target {
                repo: repo.id.clone(),
                checkout: checkout.id.clone(),
                session: session.id.clone(),
            },
            rows.len() + 1,
            [&name, &repo.name, &checkout_title(repo, checkout)],
            pi_badge(&status),
            app.navigation.active_session.as_ref() == Some(&session.id),
        ));
    }
    let state = cx.new(|cx| CommandState::new(window, cx));
    let id = state.entity_id();
    let view = cx.weak_entity();
    let confirm = Box::new(move |target: Target, window: &mut Window, cx: &mut App| {
        let _ = view.update(cx, |app, cx| {
            if !dismiss(app, id, window, cx) || !target.validate(app, cx) {
                return;
            }
            app.request_document_transition(
                Box::new(move |app, window, cx| target.activate(app, window, cx)),
                window,
                cx,
            );
        });
    });
    let picker = cx.new(|_| Picker::new(state.clone(), rows, confirm));
    open_search_dialog(app, window, cx, state, "Sessions", move |_, _, _| {
        picker.clone()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::IndexPath;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{TestAppContext, WindowOptions};
    use std::{cell::RefCell, rc::Rc};

    fn row(index: usize, name: &str, branch: &str) -> Row {
        Row::new(
            Target {
                repo: "repo".into(),
                checkout: format!("checkout-{index}"),
                session: format!("session-{index}"),
            },
            index + 1,
            [name, "Múster", branch],
            (name == "Pi").then_some("Blocked"),
            index == 0,
        )
    }

    #[test]
    fn search_matches_all_tokens_and_ranks_names_in_workspace_order() {
        let rows = [
            row(0, "run-nvim", "fix/scroll"),
            row(1, "nvim-nightly", "fix/scroll"),
            row(2, "nvim", "main"),
            row(3, "nvim", "fix/scroll"),
            row(4, "nvim", "fix/scroll"),
        ];
        assert_eq!(matching(&rows, "  "), [0, 1, 2, 3, 4]);
        assert_eq!(matching(&rows, " SCROLL  MÚS\tNvim "), [3, 4, 1, 0]);
        assert_eq!(matching(&rows, "main nvim"), [2]);

        let rows = [row(0, "nvim", "main"), row(1, "nvim main", "dev")];
        assert_eq!(matching(&rows, "nvim main"), [1, 0]);
    }

    #[test]
    fn search_ignores_decoration_and_never_caps_the_reachable_sessions() {
        let rows: Vec<_> = (0..4096).map(|i| row(i, "Pi", "main")).collect();
        for query in ["Current", "Blocked", "4096", "checkout", "session"] {
            assert!(matching(&rows, query).is_empty(), "{query}");
        }
        assert_eq!(matching(&rows, "pi main"), (0..4096).collect::<Vec<_>>());
    }

    #[gpui_kit::test]
    fn session_picker_navigates_long_lists_and_recovers_from_no_matches(cx: &mut TestAppContext) {
        let chosen = Rc::new(RefCell::new(None));
        let result = chosen.clone();
        let task = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install_palette(cx, 14.);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let state = cx.new(|cx| CommandState::new(window, cx));
                let mut rows: Vec<_> = (0..64).map(|i| row(i, "nvim", "main")).collect();
                rows.push(row(64, "nvim", "fix/scroll"));
                rows.push(row(65, "nvim", "fix/scroll"));
                cx.new(|_| {
                    Picker::new(
                        state,
                        rows,
                        Box::new(move |target, _, _| {
                            result.replace(Some(target.session));
                        }),
                    )
                })
            })
        });
        let (handle, picker) = crate::test_window::finish(cx, task).unwrap();
        for step in 0..7 {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                match step {
                    0 => picker
                        .read(cx)
                        .state
                        .clone()
                        .update(cx, |state, cx| state.focus(window, cx)),
                    1 => window.press("up", cx),
                    2 => {
                        let last = window.find(IndexPath::new(65));
                        assert!(last.visible());
                        assert_eq!(last.selected(), Some(true));
                        window.input("nvim scrollx", cx);
                    }
                    3 => {
                        assert!(window.find("session-search-empty").visible());
                        window.press("enter", cx);
                        window.press("backspace", cx);
                    }
                    4 => {
                        assert!(chosen.borrow().is_none());
                        assert_eq!(picker.read(cx).state.read(cx).matched_count(), 2);
                        assert_eq!(window.find(IndexPath::new(0)).selected(), Some(true));
                        window.press("down", cx);
                    }
                    5 => window.press("enter", cx),
                    _ => {
                        assert_eq!(chosen.take().as_deref(), Some("session-65"));
                        window.click(IndexPath::new(0), cx);
                    }
                }
            })
            .unwrap();
            cx.run_until_parked();
        }
        assert_eq!(chosen.borrow().as_deref(), Some("session-64"));
    }
}
