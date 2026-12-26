//! Window-local session search. Display order is never an activation target.
use std::{cell::Cell, rc::Rc};

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::{
    div, prelude::FluentBuilder, px, relative, rems, AnyElement, App, AppContext, Context, Entity,
    FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
};
use muster_core::workspace::{Checkout, Repo, RepoKind, Session};

use super::{dismiss, open_search_dialog};
use crate::app::TerminalWindow;
use crate::navigation::{checkout_title, foreground_program, session_title, ForegroundProgram};
use crate::sidebar::{pi_badge, session_glyph};
use crate::terminal::{PiTaskState, SessionStatus, ShellState};
use crate::theme::{
    compact::{CONTROL_RADIUS, ICON, INSET, ROW_TEXT_PX},
    Roles,
};
use crate::tooltip::RestingTooltip;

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

fn live(app: &TerminalWindow, session: &Session) -> Option<SessionStatus> {
    let terminal = app.terminals_state.terminals.get(&session.id)?;
    if terminal.checkout_id != session.checkout_id
        || app.interaction.closing_sessions.contains(&session.id)
    {
        return None;
    }
    let status = terminal.shell.session.status();
    (!matches!(status.shell, ShellState::Exited { .. })).then_some(status)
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

#[derive(Clone)]
struct Row {
    target: Target,
    label: SharedString,
    ordinal: SharedString,
    display: [SharedString; 3],
    program: Option<ForegroundProgram>,
    badge: Option<(&'static str, PiTaskState)>,
    current: bool,
    // Do not search the ordinal, Pi state or current marker.
    names: [String; 3],
}

impl Row {
    fn new(
        target: Target,
        ordinal: usize,
        [name, repo, branch]: [&str; 3],
        program: Option<ForegroundProgram>,
        badge: Option<(&'static str, PiTaskState)>,
        current: bool,
    ) -> Self {
        let mut row = Self {
            target,
            label: SharedString::default(),
            ordinal: ordinal.to_string().into(),
            display: [name, repo, branch].map(|s| s.to_owned().into()),
            program,
            badge,
            current,
            names: [name, repo, branch].map(str::to_lowercase),
        };
        row.refresh_label();
        row
    }

    // The same untruncated name feeds both the option and the tooltip.
    fn refresh_label(&mut self) {
        let [name, repo, branch] = &self.display;
        let mut label = format!("{} · {name} · {repo}", self.ordinal);
        if !branch.is_empty() {
            label.push_str(" / ");
            label.push_str(branch);
        }
        if self.current {
            label.push_str(" · Current");
        }
        if let Some((badge, _)) = self.badge {
            label.push_str(" · ");
            label.push_str(badge);
        }
        self.label = label.into();
    }

    fn render(&self, selected: bool, digits: u32, cx: &App) -> AnyElement {
        let roles = Roles::of(cx);
        let [name, repo, branch] = &self.display;
        let task = self.badge.map(|(_, task)| task);
        let ink = match task {
            Some(PiTaskState::Working) => roles.status.success,
            Some(PiTaskState::Blocked) => roles.status.warning,
            Some(PiTaskState::Error) => roles.status.danger_text,
            _ => roles.text_muted,
        };
        let glyph = session_glyph(
            self.program,
            task == Some(PiTaskState::Working),
            task == Some(PiTaskState::Blocked),
            px(ICON),
            if self.program.is_some() {
                ink
            } else {
                roles.text_muted
            },
        );
        div()
            .id(format!("session-choice-{}", self.target.session))
            .test_support()
            .size_full()
            .flex()
            .items_center()
            .px(px(INSET))
            .gap_2()
            .rounded(px(CONTROL_RADIUS))
            .when(selected, |row| row.bg(roles.row_rest(true)))
            .hover(move |style| style.bg(roles.row_hover(selected)))
            .active(move |style| style.bg(roles.pressed))
            .text_size(px(ROW_TEXT_PX))
            .text_color(roles.text_muted)
            .whitespace_nowrap()
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .w(rems(0.5 * digits as f32))
                    .text_right()
                    .child(self.ordinal.clone()),
            )
            .child(glyph)
            .child(
                div()
                    .flex_none()
                    .w(relative(0.22))
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(roles.text)
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .when(!branch.is_empty(), |repo| repo.max_w(relative(0.4)))
                            .child(repo.clone()),
                    )
                    .when(!branch.is_empty(), |context| {
                        context.child("/").child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(branch.clone()),
                        )
                    }),
            )
            .when(self.current, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(roles.text)
                        .child("Current"),
                )
            })
            .when_some(self.badge, |row, (badge, _)| {
                row.child(div().flex_none().text_xs().text_color(ink).child(badge))
            })
            .when(selected && !self.current && self.badge.is_none(), |row| {
                row.child(div().flex_none().text_xs().child("Enter"))
            })
            .resting_tooltip(self.label.clone())
            .into_any_element()
    }
}

fn matching(rows: &[impl std::borrow::Borrow<Row>], query: &str) -> Vec<usize> {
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
        let row = row.borrow();
        let name = &row.names[0];
        if *name == query {
            exact.push(index);
            continue;
        }
        if !tokens
            .iter()
            .all(|token| row.names.iter().any(|name| name.contains(token)))
        {
            continue;
        }
        if tokens.contains(&name.as_str()) {
            token_match.push(index);
        } else if tokens.iter().any(|token| name.starts_with(token)) {
            prefix.push(index);
        } else {
            other.push(index);
        }
    }
    // A repository or branch search often fills only the last bucket.
    let mut buckets = [exact, token_match, prefix, other]
        .into_iter()
        .filter(|bucket| !bucket.is_empty());
    let mut matches = buckets.next().unwrap_or_default();
    for bucket in buckets {
        matches.extend(bucket);
    }
    matches
}

type Confirm = dyn Fn(Target, &mut Window, &mut App);

pub(super) struct Picker {
    state: Entity<CommandState>,
    rows: Vec<Rc<Row>>,
    query: SharedString,
    matches: Vec<usize>,
    installed_selection: Option<Rc<Cell<usize>>>,
    confirm: Box<Confirm>,
}

impl Picker {
    fn new(state: Entity<CommandState>, rows: Vec<Row>, confirm: Box<Confirm>) -> Self {
        Self {
            state,
            matches: (0..rows.len()).collect(),
            installed_selection: None,
            rows: rows.into_iter().map(Rc::new).collect(),
            query: SharedString::default(),
            confirm,
        }
    }

    pub(super) fn refresh_badges<'a>(
        &mut self,
        status: impl Fn(&str) -> Option<&'a SessionStatus>,
        cx: &mut Context<Self>,
    ) {
        // Keep the search snapshot and indices stable. The active command
        // model may still reference a row until the next render.
        let mut changed = false;
        for row in &mut self.rows {
            let badge =
                status(&row.target.session).and_then(|status| pi_badge(status).zip(status.pi_task));
            if row.badge != badge {
                let row = Rc::make_mut(row);
                row.badge = badge;
                row.refresh_label();
                changed = true;
            }
        }
        if changed {
            self.installed_selection = None;
            cx.notify();
        }
    }

    fn item(&self, position: usize, index: usize, selected: Rc<Cell<usize>>) -> CommandItem {
        let row = self.rows[index].clone();
        let digits = self.rows.len().ilog10() + 1;
        super::compact_result(row.label.clone(), move |cx| {
            row.render(position == selected.get(), digits, cx)
        })
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let position = self
            .state
            .read(cx)
            .selected_index()
            .map_or(0, |index| index.row);
        // CommandState retains the installed items. Reinstalling custom children
        // forces GPUI Kit to measure every result, even on unrelated redraws.
        if let Some(selected) = &self.installed_selection {
            selected.set(position);
            return self.state.clone().into_any_element();
        }
        let search = cx.weak_entity();
        let confirm = search.clone();
        let presented = self.query.clone();
        let selected = Rc::new(Cell::new(position));
        self.installed_selection = Some(selected.clone());
        Command::new(&self.state)
            .aria_label("Switch session")
            .placeholder("Search terminals or worktrees…")
            .bordered(false)
            .filterable(false)
            .items(
                self.matches
                    .iter()
                    .enumerate()
                    .map(|(position, &index)| self.item(position, index, selected.clone())),
            )
            .on_select(move |index, _, _| selected.set(index.row))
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
                super::picker_footer(
                    "session-search-footer",
                    "Switch session",
                    state.matched_count() > 0,
                    cx,
                )
            })
            .on_query(move |_, _, cx| {
                let _ = search.update(cx, |picker, cx| {
                    let query = picker.state.read(cx).query(cx);
                    if picker.query != query {
                        picker.matches = matching(&picker.rows, &query);
                        picker.query = query;
                        picker.installed_selection = None;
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
            .into_any_element()
    }
}

pub(super) fn open(
    app: &mut TerminalWindow,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let mut rows = Vec::new();
    for (repo, checkout, session) in candidates(app) {
        let Some(status) = live(app, session) else {
            continue;
        };
        let program = foreground_program(status.foreground.app.as_deref());
        let name = session_title(&session.name, status.foreground.app.as_deref());
        // A plain directory has no branch. A Git branch can legitimately
        // have the same name as its repository; keep both in that case.
        let branch = if repo.kind == RepoKind::Plain && checkout.branch.is_none() {
            String::new()
        } else {
            checkout_title(repo, checkout)
        };
        rows.push(Row::new(
            Target {
                repo: repo.id.clone(),
                checkout: checkout.id.clone(),
                session: session.id.clone(),
            },
            rows.len() + 1,
            [&name, &repo.name, &branch],
            program,
            pi_badge(&status).zip(status.pi_task),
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
    let sessions = picker.downgrade();
    open_search_dialog(
        app,
        window,
        cx,
        state,
        |dialog, cx| super::compact_dialog(dialog, cx, "Sessions"),
        move |_, _, _| picker.clone(),
    );
    if let Some(palette) = &mut app.dialogs.command_palette {
        palette.sessions = Some(sessions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::compact::ROW_HEIGHT;
    use gpui_kit::component::IndexPath;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{TestAppContext, WindowOptions};
    use std::cell::RefCell;

    fn row(index: usize, name: &str, branch: &str) -> Row {
        Row::new(
            Target {
                repo: "repo".into(),
                checkout: format!("checkout-{index}"),
                session: format!("session-{index}"),
            },
            index + 1,
            [name, "Múster", branch],
            foreground_program(Some(name)),
            (name == "Pi").then_some(("Blocked", PiTaskState::Blocked)),
            index == 0,
        )
    }

    #[test]
    fn duplicate_sessions_keep_distinct_full_labels_and_targets() {
        let branch = "feature/terminal-switching-with-a-very-long-branch-name";
        let rows = [row(0, "Pi", branch), row(1, "Pi", branch)];
        assert_eq!(
            &*rows[0].label,
            format!("1 · Pi · Múster / {branch} · Current · Blocked")
        );
        assert_eq!(
            &*rows[1].label,
            format!("2 · Pi · Múster / {branch} · Blocked")
        );
        assert_ne!(rows[0].target.session, rows[1].target.session);
        assert_eq!(&*row(2, "sh", "Múster").label, "3 · sh · Múster / Múster");
        assert_eq!(&*row(3, "sh", "").label, "4 · sh · Múster");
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
    fn search_keeps_all_rank_buckets_stable_across_duplicate_names() {
        let rows = [
            row(0, "run-pi", "main"),
            row(1, "pi-tools", "main"),
            row(2, "pi", "main"),
            row(3, "Pi Main", "dev"),
            row(4, "pi", "main"),
            row(5, "PI MAIN", "dev"),
            row(6, "sh", "pi/main"),
        ];
        assert_eq!(matching(&rows, " pi Main "), [3, 5, 2, 4, 1, 0, 6]);
        assert_eq!(matching(&rows, " MÚSTER "), [0, 1, 2, 3, 4, 5, 6]);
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
    fn status_updates_keep_the_filtered_target_and_clear_unverified_badges(
        cx: &mut TestAppContext,
    ) {
        use crate::terminal::{Foreground, StreamState};
        let chosen = Rc::new(RefCell::new(None));
        let result = chosen.clone();
        let task = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install_palette(cx, 14.);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let state = cx.new(|cx| CommandState::new(window, cx));
                let rows = vec![
                    row(0, "nvim", "main"),
                    row(1, "Pi", "one"),
                    row(2, "Pi", "two"),
                ];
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
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            picker
                .read(cx)
                .state
                .clone()
                .update(cx, |state, cx| state.focus(window, cx));
            window.input("pi", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert_eq!(picker.read(cx).matches, [1, 2]);
            window.press("down", cx);
        })
        .unwrap();
        let mut status = SessionStatus {
            generation: 1,
            shell: ShellState::Running,
            foreground: Foreground {
                running: true,
                app: Some("pi".into()),
            },
            stream: StreamState::Open,
            poll_error: None,
            pi_task: Some(PiTaskState::Working),
            working_directory: None,
        };
        for (task, expected) in [
            (PiTaskState::Working, " · Working"),
            (PiTaskState::Done, " · Done"),
            (PiTaskState::Error, " · Failed"),
            (PiTaskState::Idle, ""),
            (PiTaskState::Blocked, " · Blocked"),
            (PiTaskState::Blocked, ""),
        ] {
            status.pi_task = Some(task);
            if task == PiTaskState::Blocked && expected.is_empty() {
                status.foreground.app = Some("cat".into());
            }
            picker.update(cx, |picker, cx| {
                picker.refresh_badges(|id| (id == "session-2").then_some(&status), cx)
            });
            cx.run_until_parked();
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                let option = window.find(IndexPath::new(1));
                assert_eq!(
                    option.label().unwrap(),
                    format!("3 · Pi · Múster / two{expected}")
                );
                assert_eq!(option.selected(), Some(true));
                assert_eq!(picker.read(cx).state.read(cx).query(cx).as_str(), "pi");
            })
            .unwrap();
        }
        cx.update_window(handle, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(chosen.borrow().as_deref(), Some("session-2"));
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
                    1 => {
                        let first = window.find("session-choice-session-0").bounds();
                        let second = window.find("session-choice-session-1").bounds();
                        assert_eq!(first.size.height, px(ROW_HEIGHT));
                        assert_eq!(second.top() - first.top(), px(ROW_HEIGHT));
                        assert!(window.try_find("session-choice-session-65").is_none());
                        assert!(window.find("session-search-footer").visible());
                        window.press("up", cx);
                    }
                    2 => {
                        let last = window.find(IndexPath::new(65));
                        assert!(last.visible());
                        assert_eq!(last.selected(), Some(true));
                        assert!(window.find("session-choice-session-65").visible());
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
                        let first = window.find(IndexPath::new(0));
                        assert_eq!(first.selected(), Some(true));
                        assert_eq!(first.label(), Some("65 · nvim · Múster / fix/scroll"));
                        assert!(window.find("session-choice-session-64").visible());
                        assert!(window.find("session-choice-session-65").visible());
                        window.press("down", cx);
                    }
                    5 => {
                        let second = window.find(IndexPath::new(1));
                        assert_eq!(second.selected(), Some(true));
                        assert_eq!(second.label(), Some("66 · nvim · Múster / fix/scroll"));
                        window.press("enter", cx);
                    }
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
