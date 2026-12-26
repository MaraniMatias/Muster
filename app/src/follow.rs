//! Following the work a terminal is doing into another worktree.
//!
//! A terminal row is filed under a worktree. Sometimes the work it is doing moves to
//! another one, and the row should follow: a person looking at the panel is asking
//! "where is the thing I am working on", and the answer is the worktree, not the
//! directory a shell happened to be started in.
//!
//! What moves is the **row**. The process, its scrollback and its window stay exactly
//! where they are: nothing here writes to a terminal, feeds a directory to a shell, or
//! tells a program in front of the shell where to go. A program in front of the shell
//! is a program's own business, and a `cd` is the person's.
//!
//! Only an idle shell's directory identifies where its row belongs. A program
//! in front of the shell can work somewhere other than where it was started.
//!
//! * **A move needs a destination that is a registered checkout.** The deepest
//!   registered root wins, a nested Git checkout this app does not know about is never
//!   folded into its parent, and two roots that are one directory are ambiguous.
//! * **A person who moved a terminal by hand wins.** A move the person made is not
//!   undone by an observation that is older than it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::{Context, Task};
use muster_core::settings::FollowWorktree;

use crate::app::TerminalWindow;

/// The registered checkouts, resolved once per pass.
///
/// The roots are canonicalized when the snapshot is taken, so a checkout that is
/// renamed under it is not a checkout that moved.
pub(crate) struct CheckoutRoots {
    /// The checkout each root belongs to, deepest first.
    ids: Vec<(PathBuf, String)>,
}

impl CheckoutRoots {
    /// The checkouts this pass knows, from their roots.
    pub(crate) fn new(checkouts: &[(String, PathBuf)]) -> Self {
        let mut ids: Vec<(PathBuf, String)> = checkouts
            .iter()
            .filter_map(|(id, path)| Some((path.canonicalize().ok()?, id.clone())))
            .collect();
        ids.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        Self { ids }
    }

    /// The checkout a directory belongs to, when exactly one of them can be meant.
    ///
    /// `None` is the answer for a directory outside every registered checkout, for one
    /// inside a Git checkout this app does not know about, and for one that two
    /// registered roots could be: none of those is a worktree to move a row into.
    pub(crate) fn checkout_of(&self, directory: &Path) -> Option<&str> {
        if !directory.is_absolute() {
            return None;
        }
        let directory = directory.canonicalize().ok()?;
        let mut candidates = self
            .ids
            .iter()
            .filter(|(root, _)| directory.starts_with(root));
        let (root, id) = candidates.next()?;
        if candidates.next().is_some_and(|(other, _)| other == root)
            || directory
                .ancestors()
                .take_while(|path| *path != root)
                .any(muster_core::navigation::has_repository_marker)
        {
            return None;
        }
        Some(id)
    }
}

/// One terminal, as the follow logic sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FollowTerminal {
    /// The terminal's own id.
    pub(crate) id: String,
    /// Where the shell is, as the operating system recorded it.
    pub(crate) shell_directory: Option<String>,
    pub(crate) foreground_running: bool,
}

/// What the follow logic remembers about one terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FollowState {
    /// When the person last moved this terminal by hand.
    ///
    /// A move the person made is not undone by an observation that is older than it.
    pub(crate) manual_at: Option<Instant>,
    /// The shell's directory at the last pass.
    pub(crate) shell_directory: Option<String>,
    /// When that directory last changed.
    pub(crate) shell_changed_at: Option<Instant>,
}

/// What one pass needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FollowInput {
    pub(crate) mode: FollowWorktree,
    /// The terminals, with what is in front of each shell.
    pub(crate) terminals: Vec<FollowTerminal>,
    /// The registered checkouts, with their canonical roots.
    pub(crate) checkouts: Vec<(String, PathBuf)>,
    /// What the last pass remembered.
    pub(crate) states: HashMap<String, FollowState>,
    pub(crate) now: Instant,
}

/// What one pass found.
pub(crate) struct FollowOutcome {
    /// What the pass remembered.
    pub(crate) states: HashMap<String, FollowState>,
    /// The rows the shell's own directory moved.
    pub(crate) cd_moves: Vec<(String, String)>,
}

pub(crate) fn run(input: FollowInput) -> FollowOutcome {
    let mut states = input.states;
    let mut cd_moves = Vec::new();
    if input.mode.follows_cd() {
        let roots = CheckoutRoots::new(&input.checkouts);
        for terminal in &input.terminals {
            if terminal.foreground_running {
                continue;
            }
            let Some(directory) = terminal.shell_directory.as_deref() else {
                continue;
            };
            let state = states.entry(terminal.id.clone()).or_default();
            if state.shell_directory.as_deref() != Some(directory) {
                state.shell_directory = Some(directory.to_string());
                state.shell_changed_at = Some(input.now);
            }
            // A move the person made wins over a change that is older than it.
            if state.manual_at.is_some_and(|manual| {
                state
                    .shell_changed_at
                    .is_some_and(|changed| changed <= manual)
            }) {
                continue;
            }
            let Some(checkout) = roots.checkout_of(Path::new(directory)) else {
                continue;
            };
            cd_moves.push((terminal.id.clone(), checkout.to_string()));
        }
    }

    FollowOutcome { states, cd_moves }
}

type CheckoutIdentity = (String, Option<(u64, u64)>);

fn checkout_identities(checkouts: &[(String, PathBuf)]) -> Vec<CheckoutIdentity> {
    use std::os::unix::fs::MetadataExt;
    checkouts
        .iter()
        .map(|(id, path)| {
            (
                id.clone(),
                path.metadata()
                    .ok()
                    .map(|metadata| (metadata.dev(), metadata.ino())),
            )
        })
        .collect()
}

impl TerminalWindow {
    /// Runs the follow pass and moves the rows it found.
    ///
    /// Resolve checkout roots off the window thread.
    pub(crate) fn run_follow_pass(&mut self, cx: &mut Context<Self>) {
        if self.interaction.closing
            || !self.terminals_state.follow_worktree.follows_cd()
            || self.terminals_state.follow_task.is_some()
        {
            return;
        }
        let input = self.follow_input();
        let revision = self.terminals_state.follow_revision;
        let navigation_revision = self.navigation.revision;
        let identities = checkout_identities(&input.checkouts);
        let work_input = input.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { run(work_input) });
        self.retain_follow_pass(input, revision, navigation_revision, identities, worker, cx);
    }

    /// A preference change invalidates a delayed answer even after off -> on. Keep
    /// the in-flight task until it exits, so a new poll cannot overlap its worker.
    pub(crate) fn set_follow_worktree(&mut self, mode: FollowWorktree) {
        if self.terminals_state.follow_worktree == mode {
            return;
        }
        self.terminals_state.follow_revision = self.terminals_state.follow_revision.wrapping_add(1);
        for state in self.terminals_state.follow_states.values_mut() {
            state.shell_directory = None;
            state.shell_changed_at = None;
        }
        self.terminals_state.follow_worktree = mode;
    }

    fn follow_input(&self) -> FollowInput {
        let mut terminals: Vec<FollowTerminal> = self
            .terminals_state
            .terminals
            .iter()
            .map(|(id, terminal)| {
                let status = terminal.shell.session.status();
                FollowTerminal {
                    id: id.clone(),
                    shell_directory: status.working_directory,
                    foreground_running: status.foreground.running || status.poll_error.is_some(),
                }
            })
            .collect();
        terminals.sort_by(|left, right| left.id.cmp(&right.id));
        let checkouts: Vec<(String, PathBuf)> = self
            .navigation
            .repos
            .iter()
            .flat_map(|repo| repo.checkouts.iter())
            .filter(|checkout| {
                !checkout.is_missing
                    && !self.navigation.archived.contains(&checkout.id)
                    && !self.interaction.removing_checkouts.contains(&checkout.id)
            })
            .map(|checkout| (checkout.id.clone(), PathBuf::from(&checkout.canonical_path)))
            .collect();
        FollowInput {
            mode: self.terminals_state.follow_worktree,
            terminals,
            checkouts,
            states: self.terminals_state.follow_states.clone(),
            now: Instant::now(),
        }
    }

    fn retain_follow_pass(
        &mut self,
        input: FollowInput,
        revision: u64,
        navigation_revision: u64,
        identities: Vec<CheckoutIdentity>,
        worker: Task<FollowOutcome>,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn(async move |view, cx| {
            let outcome = worker.await;
            let _ = view.update(cx, |app, cx| {
                app.terminals_state.follow_task = None;
                let current = app.follow_input();
                if app.interaction.closing
                    || app.terminals_state.follow_revision != revision
                    || app.navigation.revision != navigation_revision
                    || current.terminals != input.terminals
                    || current.checkouts != input.checkouts
                    || checkout_identities(&current.checkouts) != identities
                {
                    return;
                }
                app.terminals_state.follow_states = outcome.states;
                for (terminal, checkout) in outcome.cd_moves {
                    app.apply_follow_move(&terminal, &checkout, cx);
                }
            });
        });
        self.terminals_state.follow_task = Some(task);
    }

    /// A terminal's row moves to another worktree.
    ///
    /// The row moves; the process, its scrollback and its window do not. Nothing here
    /// writes to the terminal or feeds a directory to a shell.
    fn apply_follow_move(&mut self, terminal: &str, checkout: &str, cx: &mut Context<Self>) {
        let Some(session) = self.navigation.session(terminal).cloned() else {
            return;
        };
        if session.checkout_id == checkout
            || !self.terminals_state.terminals.contains_key(terminal)
            || self.interaction.removing_checkouts.contains(checkout)
            || self
                .interaction
                .removing_checkouts
                .contains(&session.checkout_id)
        {
            return;
        }
        // What the person was looking at before the move. A person who had navigated
        // somewhere else keeps what they were looking at: the move is about a row, not
        // about where the window looks.
        let previous_checkout = self.navigation.active_checkout.clone();
        let previous = self.navigation.active_session.clone();
        let previous_revision = self.navigation.revision;
        let mut selected = self.navigation.selected_by_checkout.clone();
        selected.retain(|_, id| id != terminal);
        let visible = previous.as_deref() == Some(terminal)
            && self.document_pane.open_document.is_none()
            && self.document_pane.document_target.is_none()
            && self.diff_pane.open_diff.is_none();
        let index = self
            .navigation
            .checkout(checkout)
            .map(|checkout| checkout.sessions.len())
            .unwrap_or(0);
        if self
            .navigation
            .move_session(terminal, checkout, index)
            .is_err()
        {
            return;
        }
        if let Some(live) = self.terminals_state.terminals.get_mut(terminal) {
            live.checkout_id = checkout.into();
        }
        if visible {
            self.frame.focus_pending = true;
        } else {
            // move_session selects its destination. Undo that navigation for a row
            // moving behind a document, diff, empty pane, or another terminal.
            self.navigation.active_checkout = previous_checkout;
            self.navigation.active_session = previous;
            self.navigation.revision = previous_revision;
            self.navigation.selected_by_checkout = selected;
        }
        self.persist();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::AppContext;

    fn terminal(id: &str, directory: &Path) -> FollowTerminal {
        FollowTerminal {
            id: id.into(),
            shell_directory: Some(directory.to_string_lossy().into_owned()),
            foreground_running: false,
        }
    }

    fn roots() -> (tempfile::TempDir, Vec<(String, PathBuf)>) {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let checkouts = vec![
            ("checkout:first".to_string(), first.canonicalize().unwrap()),
            (
                "checkout:second".to_string(),
                second.canonicalize().unwrap(),
            ),
        ];
        (temp, checkouts)
    }

    #[test]
    fn a_move_the_person_made_wins_over_an_older_observation() {
        let (_temp, checkouts) = roots();
        let shell = terminal("t1", &checkouts[1].1);
        let now = Instant::now();
        let state = FollowState {
            manual_at: Some(now),
            shell_directory: shell.shell_directory.clone(),
            shell_changed_at: Some(now - std::time::Duration::from_secs(1)),
        };
        let outcome = run(FollowInput {
            mode: FollowWorktree::Cd,
            terminals: vec![shell],
            checkouts,
            states: HashMap::from([("t1".into(), state)]),
            now,
        });
        assert!(outcome.cd_moves.is_empty());
    }

    #[test]
    fn a_directory_outside_every_registered_checkout_moves_nothing() {
        let (temp, checkouts) = roots();
        let outcome = run(FollowInput {
            mode: FollowWorktree::Cd,
            terminals: vec![terminal("t1", temp.path())],
            checkouts,
            states: HashMap::new(),
            now: Instant::now(),
        });
        assert!(outcome.cd_moves.is_empty());
    }

    #[test]
    fn the_shells_directory_is_followed_only_when_no_process_is_in_front() {
        let (_temp, checkouts) = roots();
        let plain = terminal("t1", &checkouts[1].1);
        let mut busy = terminal("t2", &checkouts[1].1);
        busy.foreground_running = true;
        let outcome = run(FollowInput {
            mode: FollowWorktree::Cd,
            terminals: vec![plain, busy],
            checkouts,
            states: HashMap::new(),
            now: Instant::now(),
        });
        assert_eq!(
            outcome.cd_moves,
            vec![("t1".into(), "checkout:second".into())]
        );
    }

    #[test]
    fn a_follow_is_off_when_the_setting_says_so() {
        let (_temp, checkouts) = roots();
        let outcome = run(FollowInput {
            mode: FollowWorktree::Off,
            terminals: vec![terminal("t1", &checkouts[1].1)],
            checkouts,
            states: HashMap::new(),
            now: Instant::now(),
        });
        assert!(outcome.cd_moves.is_empty());
    }

    struct WindowFixture {
        _directory: tempfile::TempDir,
        handle: gpui_kit::AnyWindowHandle,
        view: gpui_kit::Entity<TerminalWindow>,
        shell: crate::terminal::TerminalSession,
        source: String,
        target: String,
        /// The two checkouts' own directories, so a test acts on the ones the
        /// fixture registered rather than on a second pair of its own.
        checkouts: Vec<PathBuf>,
    }

    fn open_window(cx: &mut gpui_kit::TestAppContext) -> WindowFixture {
        use crate::workspace::{Repo, Session, SessionStatus as SavedSessionStatus, SessionType};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let (directory, checkouts) = roots();
        let first = Repo::plain(&checkouts[0].1, "first").unwrap();
        let second = Repo::plain(&checkouts[1].1, "second").unwrap();
        let source = first.checkouts[0].id.clone();
        let target = second.checkouts[0].id.clone();
        let backend = Arc::new(crate::pty::TerminalBackend::default());
        let mut config = crate::terminal::TerminalSessionConfig::new(
            format!("follow-{}", source),
            checkouts[0].1.clone(),
            80,
            24,
            Some(PathBuf::from("/bin/sh")),
        );
        config.args = Some(vec!["-c".into(), "set -m; cat; :".into()]);
        config.status_interval = Duration::from_millis(10);
        let shell = crate::terminal::TerminalSession::spawn(backend.clone(), config).unwrap();
        // The child starts once the size it will keep is known: a session with
        // no view is sized here. `start_at` applies that size and starts the
        // child in one step, so the size is settled before the view measures
        // its own: a queued resize would land after the view's size and put
        // the grid back at the older one.
        shell.start_at(80, 24).expect("the session takes its size");
        let deadline = Instant::now() + Duration::from_secs(5);
        while shell.status().foreground.app.as_deref() != Some("cat") {
            assert!(
                Instant::now() < deadline,
                "the fixture's foreground process starts"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install(cx);
        });
        let window_shell = shell.clone();
        let window_backend = backend.clone();
        let window_source = source.clone();
        let window_target = target.clone();
        let task = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut app = TerminalWindow::with_session(
                        window_shell.clone(),
                        window_backend.clone(),
                        window,
                        cx,
                    );
                    app.navigation.merge(
                        muster_core::navigation::OpenedDirectory {
                            repo: first,
                            checkout_id: window_source.clone(),
                        },
                        true,
                    );
                    app.navigation.merge(
                        muster_core::navigation::OpenedDirectory {
                            repo: second,
                            checkout_id: window_target.clone(),
                        },
                        false,
                    );
                    app.navigation.add_session(
                        Session {
                            id: window_shell.id().into(),
                            checkout_id: window_source.clone(),
                            name: "sh".into(),
                            created_at: "test".into(),
                            session_type: SessionType::Shell,
                            status: SavedSessionStatus::Active,
                        },
                        Some(app.navigation.revision),
                    );
                    app.terminals_state
                        .terminals
                        .get_mut(window_shell.id())
                        .unwrap()
                        .checkout_id = window_source.clone();
                    app.set_follow_worktree(FollowWorktree::Cd);
                    app
                })
            })
        });
        let (handle, view) = crate::test_window::finish(cx, task).unwrap();
        for _ in 0..3 {
            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
        WindowFixture {
            _directory: directory,
            handle,
            view,
            shell,
            source,
            target,
            checkouts: checkouts.into_iter().map(|(_, path)| path).collect(),
        }
    }

    fn close_window(fixture: WindowFixture, cx: &mut gpui_kit::TestAppContext) {
        cx.update_window(fixture.handle, |_, window, _| window.remove_window())
            .unwrap();
        fixture.shell.close().wait().unwrap();
        cx.run_until_parked();
    }

    /// Delay a computed row move to exercise production revalidation.
    fn delayed_move(fixture: &WindowFixture, cx: &mut gpui_kit::TestAppContext) {
        use std::time::Duration;
        fixture.view.update(cx, |app, cx| {
            let input = app.follow_input();
            let states = input.states.clone();
            let cd_moves = vec![(fixture.shell.id().into(), fixture.target.clone())];
            let executor = cx.background_executor().clone();
            let worker = executor.clone().spawn(async move {
                executor.timer(Duration::from_secs(1)).await;
                FollowOutcome { states, cd_moves }
            });
            let identities = checkout_identities(&input.checkouts);
            app.retain_follow_pass(
                input,
                app.terminals_state.follow_revision,
                app.navigation.revision,
                identities,
                worker,
                cx,
            );
        });
        cx.run_until_parked();
    }

    fn finish_delay(cx: &mut gpui_kit::TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }

    /// A window with a shell that is sitting in `sitting_in` while its row is
    /// filed under the first checkout.
    ///
    /// Nothing is in front of the shell, so the shell's directory is the
    /// terminal's own and the follow can act on it.
    fn open_idle_window(cx: &mut gpui_kit::TestAppContext, sitting_in: &Path) -> WindowFixture {
        use crate::workspace::{Repo, Session, SessionStatus as SavedSessionStatus, SessionType};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let (directory, checkouts) = roots();
        let first = Repo::plain(&checkouts[0].1, "first").unwrap();
        let second = Repo::plain(&checkouts[1].1, "second").unwrap();
        let source = first.checkouts[0].id.clone();
        let target = second.checkouts[0].id.clone();
        let backend = Arc::new(crate::pty::TerminalBackend::default());
        let mut config = crate::terminal::TerminalSessionConfig::new(
            format!("follow-idle-{}", source),
            sitting_in.to_path_buf(),
            80,
            24,
            Some(PathBuf::from("/bin/sh")),
        );
        // No arguments: the shell waits at its prompt with nothing in front of
        // it, which is the state the shell's directory is read in.
        config.args = Some(Vec::new());
        config.status_interval = Duration::from_millis(10);
        let shell = crate::terminal::TerminalSession::spawn(backend.clone(), config).unwrap();
        shell.start_at(80, 24).expect("the session takes its size");
        let deadline = Instant::now() + Duration::from_secs(5);
        while shell.status().working_directory.is_none() {
            assert!(
                Instant::now() < deadline,
                "the fixture's shell reports its directory"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install(cx);
        });
        let window_shell = shell.clone();
        let window_backend = backend.clone();
        let window_source = source.clone();
        let window_target = target.clone();
        let task = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut app = TerminalWindow::with_session(
                        window_shell.clone(),
                        window_backend.clone(),
                        window,
                        cx,
                    );
                    app.navigation.merge(
                        muster_core::navigation::OpenedDirectory {
                            repo: first,
                            checkout_id: window_source.clone(),
                        },
                        true,
                    );
                    app.navigation.merge(
                        muster_core::navigation::OpenedDirectory {
                            repo: second,
                            checkout_id: window_target.clone(),
                        },
                        false,
                    );
                    app.navigation.add_session(
                        Session {
                            id: window_shell.id().into(),
                            checkout_id: window_source.clone(),
                            name: "sh".into(),
                            created_at: "test".into(),
                            session_type: SessionType::Shell,
                            status: SavedSessionStatus::Active,
                        },
                        Some(app.navigation.revision),
                    );
                    app.terminals_state
                        .terminals
                        .get_mut(window_shell.id())
                        .unwrap()
                        .checkout_id = window_source.clone();
                    app.set_follow_worktree(FollowWorktree::Cd);
                    app
                })
            })
        });
        let (handle, view) = crate::test_window::finish(cx, task).unwrap();
        for _ in 0..3 {
            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
        WindowFixture {
            _directory: directory,
            handle,
            view,
            shell,
            source,
            target,
            checkouts: checkouts.into_iter().map(|(_, path)| path).collect(),
        }
    }

    /// A shell that changes directory files its row under the checkout it moved to.
    #[gpui_kit::test]
    fn a_shell_that_changes_directory_moves_its_row(cx: &mut gpui_kit::TestAppContext) {
        use std::time::{Duration, Instant};
        let (_directory, checkouts) = roots();
        let fixture = open_idle_window(cx, &checkouts[0].1);
        let second = fixture.checkouts[1].clone();
        fixture
            .shell
            .send_text(&format!("cd {}\n", second.display()))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture.shell.status().working_directory.as_deref() != Some(second.to_str().unwrap())
        {
            assert!(
                Instant::now() < deadline,
                "the shell reports the directory it moved to: {:?}",
                fixture.shell.status().working_directory
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        fixture
            .view
            .update(cx, |app, cx| app.start_follow_watch(cx));
        cx.run_until_parked();
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.source
            );
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.target
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn an_unchanged_delayed_pass_reaches_the_production_row_move(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        delayed_move(&fixture, cx);
        finish_delay(cx);
        fixture.view.read_with(cx, |app, _| {
            assert!(app.terminals_state.follow_task.is_none());
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.target
            );
            assert_eq!(
                app.navigation
                    .session(fixture.shell.id())
                    .unwrap()
                    .checkout_id,
                fixture.target
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn a_checkout_reserved_during_a_pass_invalidates_the_result(cx: &mut gpui_kit::TestAppContext) {
        let fixture = open_window(cx);
        delayed_move(&fixture, cx);
        fixture.view.update(cx, |app, _| {
            app.interaction
                .removing_checkouts
                .insert(fixture.target.clone());
        });
        finish_delay(cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.source
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn a_delayed_pass_keeps_authoritative_maps_and_never_overwrites_a_manual_move(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        let manual = Instant::now() - std::time::Duration::from_secs(1);
        fixture.view.update(cx, |app, _| {
            app.terminals_state
                .follow_states
                .entry(fixture.shell.id().into())
                .or_default()
                .manual_at = Some(manual);
        });
        delayed_move(&fixture, cx);
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                assert_eq!(
                    app.terminals_state.follow_states[fixture.shell.id()].manual_at,
                    Some(manual)
                );
                let revision = app.terminals_state.follow_revision;
                app.move_terminal(fixture.shell.id(), &fixture.source, 0, window, cx);
                assert!(app.terminals_state.follow_revision > revision);
                app.run_follow_pass(cx);
                assert!(
                    app.terminals_state.follow_task.is_some(),
                    "a second poll cannot start another pass"
                );
            });
        })
        .unwrap();
        finish_delay(cx);
        fixture.view.read_with(cx, |app, _| {
            assert!(app.terminals_state.follow_task.is_none());
            assert_eq!(
                app.navigation
                    .session(fixture.shell.id())
                    .unwrap()
                    .checkout_id,
                fixture.source
            );
            assert_ne!(
                app.terminals_state.follow_states[fixture.shell.id()].manual_at,
                Some(manual)
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn disabling_and_reenabling_follow_invalidates_a_delayed_pass(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        delayed_move(&fixture, cx);
        fixture.view.update(cx, |app, _| {
            app.set_follow_worktree(FollowWorktree::Off);
            app.set_follow_worktree(FollowWorktree::Cd);
        });
        finish_delay(cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.navigation
                    .session(fixture.shell.id())
                    .unwrap()
                    .checkout_id,
                fixture.source
            );
            assert!(app.terminals_state.follow_states.is_empty());
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn a_second_terminal_arriving_during_a_pass_invalidates_its_matching(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        delayed_move(&fixture, cx);
        fixture.view.update(cx, |app, _| {
            let live = &app.terminals_state.terminals[fixture.shell.id()];
            let second = crate::app::LiveTerminal {
                checkout_id: live.checkout_id.clone(),
                view: live.view.clone(),
                shell: live.shell.clone(),
            };
            app.terminals_state
                .terminals
                .insert("second-row".into(), second);
        });
        finish_delay(cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.navigation
                    .session(fixture.shell.id())
                    .unwrap()
                    .checkout_id,
                fixture.source
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn an_automatic_row_move_preserves_a_document_or_empty_pane_and_updates_live_ownership(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_session = None;
            app.document_pane.document_target = Some((fixture.source.clone(), "draft.rs".into()));
            let before = (
                app.navigation.active_checkout.clone(),
                app.navigation.active_session.clone(),
                app.navigation.revision,
                app.document_pane.document_target.clone(),
            );
            let shell = app.terminals_state.terminals[fixture.shell.id()]
                .shell
                .clone();
            app.apply_follow_move(fixture.shell.id(), &fixture.target, cx);
            assert_eq!(
                (
                    app.navigation.active_checkout.clone(),
                    app.navigation.active_session.clone(),
                    app.navigation.revision,
                    app.document_pane.document_target.clone()
                ),
                before
            );
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.target
            );
            assert_eq!(
                app.navigation
                    .session(fixture.shell.id())
                    .unwrap()
                    .checkout_id,
                fixture.target
            );
            assert!(std::sync::Arc::ptr_eq(
                &shell,
                &app.terminals_state.terminals[fixture.shell.id()].shell
            ));
            assert!(app
                .navigation
                .selected_by_checkout
                .values()
                .all(|id| id != fixture.shell.id()));
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn a_document_over_the_moving_terminal_keeps_its_checkout_and_navigation(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        fixture.view.update(cx, |app, cx| {
            app.document_pane.document_target = Some((fixture.source.clone(), "draft.rs".into()));
            let before = (
                app.navigation.active_checkout.clone(),
                app.navigation.active_session.clone(),
                app.navigation.revision,
                app.document_pane.document_target.clone(),
            );
            app.apply_follow_move(fixture.shell.id(), &fixture.target, cx);
            assert_eq!(
                (
                    app.navigation.active_checkout.clone(),
                    app.navigation.active_session.clone(),
                    app.navigation.revision,
                    app.document_pane.document_target.clone()
                ),
                before
            );
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.target
            );
        });
        close_window(fixture, cx);
    }

    #[gpui_kit::test]
    fn a_visible_terminal_follows_its_row_but_a_reserved_checkout_never_receives_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let fixture = open_window(cx);
        fixture.view.update(cx, |app, cx| {
            app.interaction
                .removing_checkouts
                .insert(fixture.target.clone());
            app.apply_follow_move(fixture.shell.id(), &fixture.target, cx);
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.source
            );
            app.interaction.removing_checkouts.clear();
            app.apply_follow_move(fixture.shell.id(), &fixture.target, cx);
            assert_eq!(
                app.navigation.active_checkout.as_deref(),
                Some(fixture.target.as_str())
            );
            assert_eq!(
                app.navigation.active_session.as_deref(),
                Some(fixture.shell.id())
            );
            assert_eq!(
                app.terminals_state.terminals[fixture.shell.id()].checkout_id,
                fixture.target
            );
        });
        close_window(fixture, cx);
    }

    #[test]
    fn the_deepest_registered_root_wins_and_a_nested_unknown_one_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let nested = root.join("nested");
        std::fs::create_dir_all(nested.join(".git")).unwrap();
        let checkouts = vec![("checkout:root".to_string(), root.canonicalize().unwrap())];
        let roots = CheckoutRoots::new(&checkouts);
        assert_eq!(
            roots.checkout_of(&root),
            Some("checkout:root"),
            "a directory inside the registered root belongs to it"
        );
        assert_eq!(
            roots.checkout_of(&nested),
            None,
            "a nested Git checkout this app does not know about is not folded into its parent"
        );
        let mut registered = checkouts;
        registered.push(("checkout:nested".into(), nested.clone()));
        let roots = CheckoutRoots::new(&registered);
        assert_eq!(roots.checkout_of(&nested), Some("checkout:nested"));
        registered.push(("checkout:duplicate".into(), nested.clone()));
        assert_eq!(CheckoutRoots::new(&registered).checkout_of(&nested), None);
    }
}
