use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::VisualTestContext;
use gpui_kit::{
    AnyWindowHandle, AppContext, ClipboardItem, MouseButton, Pixels, Size, TestAppContext,
};

use super::*;
use crate::app::sidebar_tests::{close, open_git, Fixture, GitFixture};
use crate::terminal::Palette;

/// How long a test waits for a child before deciding it is not coming.
///
/// Generous, because a test that fails on a busy machine is a test about
/// scheduling, and finite, because every test in this file is bounded.
const PATIENCE: Duration = Duration::from_secs(10);

/// How often a waiting test looks.
const POLL: Duration = Duration::from_millis(10);

static NEXT_ID: AtomicU32 = AtomicU32::new(0);

fn next_id() -> String {
    format!("muster-test-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// A session running `script` under `/bin/sh`.
///
/// Not the login shell: a suite must not depend on which shell the person
/// running it has, nor on what their startup files do to a PTY.
fn session(backend: &Arc<TerminalBackend>, script: &str) -> TerminalSession {
    session_in(backend, script, &std::env::temp_dir())
}

/// The same session, in a directory of its own.
///
/// The directory is the shell's own, and a bare name is read against it: a
/// terminal that prints `LICENSE` means the file where the shell is sitting.
fn session_in(backend: &Arc<TerminalBackend>, script: &str, cwd: &Path) -> TerminalSession {
    let mut config = TerminalSessionConfig::new(
        next_id(),
        cwd.to_owned(),
        INITIAL_COLUMNS,
        INITIAL_ROWS,
        Some(PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-c".to_owned(), script.to_owned()]);
    config.status_interval = Duration::from_millis(20);
    config.drain_deadline = Duration::from_millis(500);
    let session =
        TerminalSession::spawn(Arc::clone(backend), config).expect("the test session spawns");
    // The child starts once the size it will keep is known: a session with no
    // view is sized here. `start_at` applies that size and starts the child in
    // one step, so the size is settled before the view measures its own: a
    // queued resize would land after the view's size and put the grid back at
    // the older one.
    session
        .start_at(INITIAL_COLUMNS, INITIAL_ROWS)
        .expect("the session takes the size it was opened at");
    session
}

/// Open a window over an existing session, at a size.
fn open(
    cx: &mut TestAppContext,
    size: Size<Pixels>,
    backend: &Arc<TerminalBackend>,
    session: &TerminalSession,
) -> (AnyWindowHandle, Entity<TerminalWindow>) {
    cx.update(gpui_kit::init);
    cx.update(crate::terminal::install_keys);
    let window_session = session.clone();
    let window_backend = Arc::clone(backend);
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    gpui_kit::point(px(0.), px(0.)),
                    size,
                ))),
                ..Default::default()
            },
            cx,
            move |window, cx| {
                cx.new(|cx| {
                    TerminalWindow::with_session(
                        window_session.clone(),
                        window_backend.clone(),
                        window,
                        cx,
                    )
                })
            },
        )
    });
    crate::test_window::finish(cx, task).expect("the test window opens")
}

/// Wait, bounded, for the grid to hold `wanted`.
///
/// Polls the session rather than the window on purpose: the snapshot is one
/// short lock and is readable from this thread, where a rendered frame
/// would need the event loop this test is deliberately not running.
fn wait_for_grid(session: &TerminalSession, wanted: char) -> bool {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if session
            .snapshot()
            .rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| cell.c == wanted))
        {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// Draw a few frames of `handle`.
///
/// More than one because the view measures its cell while it is painted and
/// the canvas that publishes the measurement is laid out in the next frame's
/// prepaint. A single frame therefore measures nothing, which is a property
/// of the frame order and not of the window.
fn settle(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    for _ in 0..3 {
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("the window renders a frame");
        cx.run_until_parked();
    }
}

#[test]
fn measured_width_cache_admits_a_bounded_warm_working_set() {
    let mut widths = WidthCache::new();
    let unique_names = (0..=MAX_WIDTH_CACHE_ENTRIES_PER_SIZE)
        .map(|index| format!("distinct-row-{index}"))
        .collect::<Vec<_>>();

    for name in &unique_names {
        if should_cache_width(&widths, 12, name) {
            widths
                .entry(12)
                .or_default()
                .insert(name.clone(), name.len() as f32);
        }
    }
    assert_eq!(widths[&12].len(), MAX_WIDTH_CACHE_ENTRIES_PER_SIZE);
    let warm_hits = unique_names
        .iter()
        .filter(|name| widths[&12].contains_key(name.as_str()))
        .count();
    assert_eq!(warm_hits, MAX_WIDTH_CACHE_ENTRIES_PER_SIZE);
    for _ in 0..2 {
        for name in &unique_names {
            assert_eq!(
                should_cache_width(&widths, 12, name),
                widths[&12].contains_key(name.as_str()),
                "repeated traversals retain admitted widths and reject new entries"
            );
        }
    }

    let mut sizes = WidthCache::new();
    for size in 0..MAX_WIDTH_CACHE_SIZES as u32 {
        sizes.entry(size).or_default();
    }
    assert!(!should_cache_width(&sizes, u32::MAX, "new-size"));
    assert_eq!(sizes.len(), MAX_WIDTH_CACHE_SIZES);
}

/// The window manager draws the frame, everywhere but Windows.
///
/// The toolkit's client-side decorations reserve a twenty-pixel band on every
/// side for the shadow they draw, and that band is a margin around the app:
/// the window's own controls sit twenty pixels away from the corner the
/// pointer goes to, and the app looks framed rather than filling the window.
/// The band is gone when the window is tiled, so the app would look different
/// maximized than it does not. The controls those decorations draw do not
/// answer the click either, so minimize, maximize and close were three buttons
/// that did nothing.
#[cfg(not(target_os = "windows"))]
#[test]
fn the_window_manager_draws_the_frame() {
    assert_eq!(
        window_frame(),
        None,
        "the window asks the window manager for its frame, not for one of its own"
    );
}

/// The window opens at the size the workspace file keeps.
///
/// The size is the window's own, and a window that was left maximized comes
/// back maximized: the toolkit zooms the window it opened at that size, so
/// un-maximizing it comes back to the size it was left at.
#[gpui_kit::test]
fn the_window_opens_at_the_size_it_was_left_at(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let options = cx.update(|cx| {
        window_bounds(
            WindowGeometry {
                width: 1000.,
                height: 700.,
                maximized: false,
            },
            cx,
        )
    });
    match options.window_bounds.expect("the window opens at a size") {
        WindowBounds::Windowed(bounds) => {
            assert_eq!(bounds.size.width, px(1000.));
            assert_eq!(bounds.size.height, px(700.));
        }
        other => panic!("a window that was left windowed opens windowed, not {other:?}"),
    }

    let options = cx.update(|cx| {
        window_bounds(
            WindowGeometry {
                width: 1000.,
                height: 700.,
                maximized: true,
            },
            cx,
        )
    });
    match options.window_bounds.expect("the window opens at a size") {
        WindowBounds::Maximized(bounds) => {
            assert_eq!(bounds.size.width, px(1000.));
            assert_eq!(bounds.size.height, px(700.));
        }
        other => panic!("a window that was left maximized opens maximized, not {other:?}"),
    }
}

/// The window's own size is kept, so the next launch opens at it.
#[gpui_kit::test]
fn the_window_keeps_the_size_it_was_left_at(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "sleep 30");
    let (handle, app_entity) = open(cx, size(px(1000.), px(700.)), &backend, &session);
    // The platform says the window's bounds changed: that is when the size is
    // read, and a window that is resized is a window that was left at another
    // size.
    cx.update_window(handle, |_, window, cx| window.bounds_changed(cx))
        .expect("the window reports its bounds");
    let geometry = app_entity.read_with(cx, |app, _| app.frame.window_geometry);
    assert_eq!(geometry.width, 1000.);
    assert_eq!(geometry.height, 700.);
    assert!(!geometry.maximized);

    session.close().wait().expect("the test session closes");
}

/// The window's own size reaches its own file.
///
/// The file is what the next launch reads, so a size that stops at the window
/// is a size nobody finds again.
#[gpui_kit::test]
fn the_window_keeps_its_size_in_its_own_file(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "sleep 30");
    let (handle, app_entity) = open(cx, size(px(1000.), px(700.)), &backend, &session);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let state_path = directory.path().join("native-window.json");
    app_entity.update(cx, |app, _| {
        app.frame.window_state_path = Some(state_path.clone());
    });
    cx.update_window(handle, |_, window, cx| window.bounds_changed(cx))
        .expect("the window reports its bounds");
    app_entity.update(cx, |app, _| app.frame.save_window_geometry());

    let saved =
        muster_core::window::load(&state_path).expect("the window's own file holds its size");
    assert_eq!(saved.width, 1000.);
    assert_eq!(saved.height, 700.);
    assert!(!saved.maximized);

    session.close().wait().expect("the test session closes");
}

#[gpui_kit::test]
fn the_terminal_renders_at_every_window_size(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    // One session behind several windows: this is about drawing, and a
    // shell per size would be a handful of orphans nobody asked for.
    let session = session(&backend, "sleep 30");
    let big = size(px(1200.), px(800.));

    for size in [
        big,
        size(px(640.), px(480.)),
        size(px(120.), px(60.)),
        size(px(1.), px(1.)),
    ] {
        let (handle, window) = open(cx, size, &backend, &session);
        settle(cx, handle);

        let grid = window.read_with(cx, |window, cx| {
            window
                .terminal()
                .expect("a spawned shell has a grid")
                .read(cx)
                .applied_size()
        });
        if size == big {
            assert!(
                grid.0 > 80 && grid.1 > 24,
                "a 1200x800 window measured {grid:?}"
            );
        } else if size.width < px(8.) || size.height < px(22.) {
            // Too small for even one cell under the line: a background and
            // nothing else. Painting half a glyph here is how a terminal
            // ends up with a column of clipped characters at its edge.
            assert_eq!(grid, (0, 0), "{size:?} measured a grid anyway");
        }

        cx.update_window(handle, |_, window, _| window.remove_window())
            .expect("the window closes");
        cx.run_until_parked();
    }

    session.close().wait().expect("the test session closes");
}

#[gpui_kit::test]
fn chrome_focus_shortcut_returns_to_the_terminal_without_using_tab(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, app_entity) = open(cx, size(px(800.), px(600.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("the window activates");
    settle(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        window.focus_next(cx);
        window.render_frame(cx);
        let terminal = app_entity.read_with(cx, |app, _| {
            app.terminal().expect("terminal is open").clone()
        });
        let terminal_focused = terminal.read(cx).focus_handle(cx).is_focused(window);
        assert!(!terminal_focused, "the test did not move focus into chrome");
        let shortcut = if cfg!(target_os = "macos") {
            "cmd-shift-escape"
        } else {
            "ctrl-shift-escape"
        };
        window.press(shortcut, cx);
        let terminal = app_entity.read_with(cx, |app, _| {
            app.terminal().expect("terminal is open").clone()
        });
        let terminal_focused = terminal.read(cx).focus_handle(cx).is_focused(window);
        assert!(
            terminal_focused,
            "the shortcut did not return focus to the PTY"
        );
    })
    .expect("the window remains open");
    let _ = session.close().wait();
}

/// Use a single backend across waves to catch retained session entries.
#[test]
#[ignore = "opens six simultaneous PTYs; run separately on limited hosts"]
fn concurrent_output_resize_and_shutdown_leave_no_live_pty() {
    let backend = Arc::new(TerminalBackend::default());
    for _ in 0..4 {
        let sessions: Vec<_> = "ABCDEF".chars().map(|marker| {
            let script = format!(
                r#"i=0; while [ "$i" -lt 2048 ]; do printf 'line %s\n' "$i"; i=$((i+1)); done; printf '{marker}'; exec cat"#
            );
            (session(&backend, &script), marker)
        }).collect();
        for (cols, rows) in [(90, 26), (132, 40), (80, 24)] {
            for (session, _) in &sessions {
                session.resize(cols, rows).unwrap();
            }
        }
        for (session, marker) in &sessions {
            assert!(wait_for_grid(session, *marker));
            session.send_text("!").unwrap();
        }
        let closing: Vec<_> = sessions
            .iter()
            .map(|(session, _)| {
                assert!(wait_for_grid(session, '!'));
                session.close()
            })
            .collect();
        for ((session, _), close) in sessions.iter().zip(closing) {
            let report = close.wait().unwrap();
            assert_eq!(report.id, session.id());
            assert!(backend.status(session.id()).is_err());
            assert!(session.send_text("closed").is_err());
        }
    }
}

/// Two real PTYs, without starting an editor or contacting an agent. Verify
/// the terminal, not just the active sidebar row, receives the first key.
#[gpui_kit::test]
fn switching_with_hidden_panels_routes_input_only_to_the_chosen_pty(cx: &mut TestAppContext) {
    let fixture = crate::app::sidebar_tests::open(cx);
    let (before, after, index) = fixture.view.read_with(cx, |app, _| {
        let current = app.navigation.active_session.as_ref().unwrap();
        let index = fixture
            .sessions
            .iter()
            .position(|id| id != current)
            .unwrap();
        let session = |id: &str| app.terminals_state.terminals[id].shell.session.clone();
        (session(current), session(&fixture.sessions[index]), index)
    });
    let handle = fixture.handle;
    cx.update_window(handle, |_, window, cx| {
        window.click("toggle-panels", cx);
        window.render_frame(cx);
        assert!(window.try_find("navigation-panel").is_none());
        window.click("titlebar-commands", cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.input("switch session", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        if index == 1 {
            window.press("down", cx);
        }
        window.press("enter", cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
        let active = fixture
            .view
            .read(cx)
            .terminal()
            .unwrap()
            .read(cx)
            .focus_handle(cx);
        assert!(active.is_focused(window));
        window.press("z", cx);
    })
    .unwrap();
    assert!(wait_for_grid(&after, 'z'));
    assert!(!before
        .snapshot()
        .rows
        .iter()
        .any(|row| row.cells.iter().any(|cell| cell.c == 'z')));
    crate::app::sidebar_tests::dispose(&fixture, cx);
}

/// Split the two identically named fixture shells between synthetic worktrees.
/// Only the membership changes; both PTYs still run cat in the temporary directory.
fn sessions_in_focus_mode(cx: &mut TestAppContext) -> Fixture {
    let fixture = super::sidebar_tests::open(cx);
    fixture.view.update(cx, |app, cx| {
        let repo = &mut app.navigation.repos[0];
        repo.kind = RepoKind::Git;
        repo.name = "Atlas".into();
        repo.checkouts[0].branch = Some("main".into());
        let mut other = repo.checkouts[0].clone();
        other.id = "scroll-worktree".into();
        other.is_primary = false;
        other.path = format!("{}/scroll", repo.root);
        other.canonical_path.clone_from(&other.path);
        other.branch = Some("fix/scroll".into());
        other.sessions.clear();
        repo.checkouts.push(other);
        app.navigation
            .folded_checkouts
            .insert("scroll-worktree".into());
        move_background_session(app, &fixture, "scroll-worktree");
        cx.notify();
    });
    let panels = if cfg!(target_os = "macos") {
        "cmd-/"
    } else {
        "ctrl-/"
    };
    cx.update_window(fixture.handle, |_, window, cx| window.press(panels, cx))
        .unwrap();
    settle(cx, fixture.handle);
    fixture
}

fn move_background_session(app: &mut TerminalWindow, fixture: &Fixture, checkout: &str) {
    let id = &fixture.sessions[0];
    app.navigation.move_session(id, checkout, 0).unwrap();
    app.terminals_state
        .terminals
        .get_mut(id)
        .unwrap()
        .checkout_id = checkout.into();
    assert!(app.navigation.select_session(&fixture.sessions[1]));
}

fn filter_sessions_by_worktree(fixture: &Fixture, cx: &mut TestAppContext) {
    let commands = if cfg!(target_os = "macos") {
        "cmd-shift-p"
    } else {
        "ctrl-shift-p"
    };
    let handle = fixture.handle;
    cx.update_window(handle, |_, window, cx| window.press(commands, cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.input("switch session", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        for id in &fixture.sessions {
            assert!(window.find(format!("session-choice-{id}")).visible());
        }
        window.input("ATLAS  scroll", cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(window
            .find(format!("session-choice-{}", fixture.sessions[0]))
            .visible());
        assert!(window
            .try_find(format!("session-choice-{}", fixture.sessions[1]))
            .is_none());
        let app = fixture.view.read(cx);
        assert_eq!(
            app.navigation.active_session.as_ref(),
            Some(&fixture.sessions[1])
        );
        let terminal = app.terminal().unwrap().read(cx);
        assert!(!terminal.focus_handle(cx).is_focused(window));
    })
    .unwrap();
}

#[gpui_kit::test]
fn session_picker_cancel_and_reopen_in_focus_mode_route_keys_to_distinct_worktrees(
    cx: &mut TestAppContext,
) {
    let fixture = sessions_in_focus_mode(cx);
    for (key, index, sentinel) in [("escape", 1, 'q'), ("enter", 0, 'z')] {
        filter_sessions_by_worktree(&fixture, cx);
        let expected = &fixture.sessions[index];
        let (terminal, session) = fixture.view.read_with(cx, |app, _| {
            let live = &app.terminals_state.terminals[expected];
            (live.view.clone(), live.shell.session.clone())
        });
        cx.update_window(fixture.handle, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(cx, fixture.handle);
        cx.update_window(fixture.handle, |_, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find("navigation-panel").is_none());
            assert!(window.try_find("inspector-panel").is_none());
            let app = fixture.view.read(cx);
            assert_eq!(app.navigation.active_session.as_ref(), Some(expected));
            assert_eq!(
                app.navigation.active_checkout.as_ref(),
                Some(&app.terminals_state.terminals[expected].checkout_id)
            );
            assert!(terminal.read(cx).focus_handle(cx).is_focused(window));
            window.press(&sentinel.to_string(), cx);
        })
        .unwrap();
        assert!(wait_for_grid(&session, sentinel));
        // The unsubmitted input is echoed by the PTY. A leaked filter or
        // command would precede the first key even if focus ended up correct.
        assert!(session.snapshot().rows.iter().any(|row| {
            row.cells
                .iter()
                .map(|cell| cell.c)
                .take_while(|&c| c != ' ')
                .eq([sentinel])
        }));
    }
    super::sidebar_tests::dispose(&fixture, cx);
}

#[gpui_kit::test]
fn session_picker_rejects_a_filtered_row_that_changed_worktrees(cx: &mut TestAppContext) {
    let fixture = sessions_in_focus_mode(cx);
    filter_sessions_by_worktree(&fixture, cx);
    fixture.view.update(cx, |app, cx| {
        assert!(app.interaction.toasts.latest_error().is_none());
        move_background_session(app, &fixture, &fixture.checkout);
        cx.notify();
    });
    settle(cx, fixture.handle);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(format!("session-choice-{}", fixture.sessions[0]), cx);
    })
    .unwrap();
    settle(cx, fixture.handle);
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.active_session.as_ref(),
            Some(&fixture.sessions[1])
        );
        assert!(app.interaction.toasts.latest_error().is_some());
    });
    super::sidebar_tests::dispose(&fixture, cx);
}

/// Alternate-buffer programs rely on retained VT state across a resize.
/// The marker is written *after* entering the buffer, before any UI action.
#[gpui_kit::test]
fn alternate_screen_survives_focus_mode_and_an_appearance_change(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, r"printf '\033[?1049h\033[2;2H@'; exec cat");
    let (handle, view) = open(cx, size(px(1120.), px(720.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);
    assert!(wait_for_grid(&session, '@'));
    for material in [
        crate::material::Material::Glass,
        crate::material::Material::Graphite,
    ] {
        cx.update_window(handle, |_, window, cx| {
            window.click("toggle-panels", cx);
            view.update(cx, |app, cx| material.apply(app, window, cx));
        })
        .unwrap();
        settle(cx, handle);
        let snapshot = session.snapshot();
        assert!(snapshot.alt_screen);
        assert!(snapshot
            .rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| cell.c == '@')));
    }
    cx.update_window(handle, |_, window, cx| window.press("x", cx))
        .unwrap();
    assert!(wait_for_grid(&session, 'x'));
    session.close().wait().unwrap();
}

/// Start output only after the palette takes focus. The child reports
/// its first line of input after dismissal, independently of terminal echo.
#[gpui_kit::test]
fn a_busy_terminal_keeps_modal_input_out_of_the_shell(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(
        &backend,
        r#"
        IFS= read -r start || exit 1
        i=0
        while [ "$i" -lt 2048 ]; do printf 'out %s\n' "$i"; i=$((i+1)); done
        printf '\033]2;output-complete\007'
        IFS= read -r answer || exit 1
        printf '\033]2;received:%s\007' "$answer"
        exec cat
    "#,
    );
    let (handle, view) = open(cx, size(px(1100.), px(740.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);
    let shortcut = if cfg!(target_os = "macos") {
        "cmd-shift-p"
    } else {
        "ctrl-shift-p"
    };
    cx.update_window(handle, |_, window, cx| window.press(shortcut, cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.has_active_dialog(cx));
        session.send_text("start\n").unwrap();
        window.input("settings", cx);
    })
    .unwrap();
    let await_title = |expected: &str, cx: &mut TestAppContext| {
        let deadline = Instant::now() + PATIENCE;
        while session.title().as_deref() != Some(expected) {
            assert!(
                Instant::now() < deadline,
                "expected {expected}, saw {:?}",
                session.title()
            );
            settle(cx, handle);
            std::thread::sleep(POLL);
        }
    };
    await_title("output-complete", cx);
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.has_active_dialog(cx));
        window.press("escape", cx);
        assert!(view
            .read(cx)
            .terminal()
            .unwrap()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window));
        window.press("z", cx);
        window.press("enter", cx);
    })
    .unwrap();
    await_title("received:z", cx);
    session.close().wait().unwrap();
}

#[gpui_kit::test]
fn command_palette_filters_commands_and_restores_terminal_focus(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, view) = open(cx, size(px(800.), px(600.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);

    let (plain, shortcut) = if cfg!(target_os = "macos") {
        ("cmd-p", "cmd-shift-p")
    } else {
        ("ctrl-p", "ctrl-shift-p")
    };
    let panels = view.read_with(cx, |app, _| app.all_panels_visible());
    let prior_focus = cx
        .update_window(handle, |_, window, cx| {
            let prior_focus = window.focused(cx).expect("the terminal has focus");
            window.press(plain, cx);
            assert!(!window.has_active_dialog(cx));
            window.press(shortcut, cx);
            prior_focus
        })
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("command").visible());
        assert!(window.has_active_dialog(cx));
        assert!(!prior_focus.is_focused(window));
        window.input("new terminal", cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.press("enter", cx);
        assert!(
            window.has_active_dialog(cx),
            "there is no New terminal action in an injected window"
        );
        window.press("escape", cx);
        assert!(
            !window.has_active_dialog(cx),
            "Escape closes a filtered palette"
        );
        assert!(prior_focus.is_focused(window), "Escape restores focus");
        window.press(shortcut, cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.input("toggle panels", cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    assert_ne!(
        view.read_with(cx, |app, _| app.all_panels_visible()),
        panels
    );
    cx.update_window(handle, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
        let terminal_focus = view.read_with(cx, |app, cx| {
            app.terminal()
                .expect("the injected terminal is present")
                .read(cx)
                .focus_handle(cx)
        });
        if terminal_focus.is_focused(window) {
            window.focus_next(cx);
        }
        assert!(!terminal_focus.is_focused(window));
        window.press(shortcut, cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.input("focus terminal", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        let terminal_focus = view.read_with(cx, |app, cx| {
            app.terminal()
                .expect("the injected terminal is present")
                .read(cx)
                .focus_handle(cx)
        });
        assert!(!window.has_active_dialog(cx));
        assert!(
            terminal_focus.is_focused(window),
            "Focus terminal returns focus to the PTY"
        );
        window.press(shortcut, cx);
    })
    .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.input("settings", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("settings-content").is_some());
        assert!(
            !window.has_active_dialog(cx),
            "Settings replaces the palette"
        );
        window.press(shortcut, cx);
        assert!(
            !window.has_active_dialog(cx),
            "the palette must not stack over Settings"
        );
        window.remove_window();
    })
    .unwrap();
    session.close().wait().unwrap();
}

#[gpui_kit::test]
fn a_focused_terminal_sends_a_keystroke_to_the_shell(cx: &mut TestAppContext) {
    // `cat` echoes exactly what it is sent, so what lands back in the grid
    // is the child's answer rather than a copy of what the test wrote.
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, _window) = open(cx, size(px(800.), px(600.)), &backend, &session);

    // Active as well as focused: `FocusState` asks both, and a press is
    // refused when either half is missing.
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("the window activates");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.press("q", cx);
    })
    .expect("the window takes a key press");
    cx.run_until_parked();

    let typed = wait_for_grid(&session, 'q');
    let _ = session.close().wait();

    assert!(typed, "the keystroke never reached the child's write path");
}

/// A click into a window the platform does not consider active makes it the
/// active one, so the next keystroke is this window's.
///
/// The press is delivered whether or not the window is key -- the toolkit's
/// view answers `acceptsFirstMouse` -- and nothing in the toolkit asks the
/// platform to make the window key in return. Coming back from another
/// desktop the click therefore lands here while the keyboard stays with the
/// application that had it.
#[gpui_kit::test]
fn a_click_into_an_inactive_window_makes_it_the_active_one(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, _window) = open(cx, size(px(800.), px(600.)), &backend, &session);
    settle(cx, handle);

    let mut cx = VisualTestContext::from_window(handle, cx);
    assert!(
        !cx.update(|window, _| window.is_window_active()),
        "the window is active before anything clicked it"
    );
    cx.simulate_mouse_down(
        gpui_kit::point(px(4.), px(40.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.run_until_parked();

    let _ = session.close().wait();
    assert!(
        cx.update(|window, _| window.is_window_active()),
        "the click left the window inactive, so the keyboard stays with the application that had it"
    );
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn scrolling_an_inactive_terminal_activates_its_window(cx: &mut TestAppContext) {
    use gpui_kit::{point, InputEvent, ScrollDelta, ScrollEvent};

    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, _) = open(cx, size(px(800.), px(600.)), &backend, &session);
    settle(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        assert!(!window.is_window_active());
        let position = window.find("muster-terminal").bounds().center();
        window.dispatch_event(
            ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert!(window.is_window_active());
        window.render_frame(cx);
        window.press("q", cx);
    })
    .unwrap();
    assert!(wait_for_grid(&session, 'q'));
    session.close().wait().unwrap();
}

/// How often the background reads run, and what that costs when nobody is
/// looking.
///
/// Hidden has to be slower than visible or the cadence is not answering the
/// question, and it has to be finite or the numbers would only move while
/// somebody watched them — a figure that is wrong the moment they look away
/// is not a cached figure.
#[test]
fn a_hidden_window_reads_less_often_but_still_reads() {
    let visible = cadence(true);
    let hidden = cadence(false);
    assert!(
        hidden.discover_every > visible.discover_every,
        "a hidden window asks Git for the worktree list as often as a visible one"
    );
    assert!(
        hidden.count_every > visible.count_every,
        "a hidden window counts lines as often as a visible one"
    );
    for ticks in [visible.count_every, hidden.count_every] {
        assert!(ticks > 0, "a cadence of zero never runs");
        assert!(
            TICK * ticks as u32 <= std::time::Duration::from_secs(5 * 60),
            "a cadence that waits minutes cannot catch up with an external change"
        );
    }
    // And the hidden cadence is a multiple of the tick, so a pass still lands
    // on a tick boundary instead of drifting against one.
    assert_eq!(hidden.count_every % TICK.as_secs(), 0);
}

/// A checkout that cannot be counted is unknown, never zero.
///
/// Zero is a claim: it says Git looked and the working tree is clean. A timed
/// out read has not looked, and drawing `+0 -0` for it would be a confident
/// answer to a question nobody asked.
#[test]
fn an_uncounted_checkout_draws_nothing_rather_than_zero() {
    let clean = DiffTotals::default();
    assert!(
        TerminalWindow::line_slot(Some(&clean)).is_none(),
        "a clean working tree draws nothing, which is not the same as unknown"
    );
    assert_eq!(
        TerminalWindow::line_slot(None),
        TerminalWindow::line_slot(Some(&clean)),
        "a checkout Git was not asked about must not be drawn as if it were clean"
    );
    assert_eq!(
        TerminalWindow::line_slot(Some(&DiffTotals {
            additions: 3,
            deletions: 1,
        })),
        Some((3, 1)),
    );
}
/// A path the terminal printed opens the file in the preview, when the file is
/// one the checkout holds.
///
/// The gesture is the terminal's own and it is pinned in the terminal's tests;
/// what is pinned here is the hop from the terminal's event to the window's
/// answer: the name is resolved through the checkout, and a name that is not a
/// file of this checkout opens nothing.
#[gpui_kit::test]
async fn a_path_the_terminal_printed_opens_the_file_in_the_preview(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    std::fs::write(fixture.root.join("code.rs"), "fn main() {}\n").unwrap();
    let backend = Arc::new(TerminalBackend::default());
    let session = session_in(&backend, "cat", &fixture.root);
    // The terminal the path was printed by, wired the way the window wires one.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let shell = Arc::new(crate::session_owner::OwnedShell {
                session: session.clone(),
                metrics: Arc::new(Mutex::new(crate::session_owner::UNMEASURED_CELL)),
            });
            let terminal =
                cx.new(|cx| TerminalView::new(session.clone(), Arc::clone(&shell.metrics), cx));
            app.terminals_state.terminals.insert(
                "link-test".to_owned(),
                LiveTerminal {
                    checkout_id: checkout.clone(),
                    view: terminal.clone(),
                    shell,
                },
            );
            app.attach_links(&terminal, &checkout, window, cx);
            terminal.update(cx, |_, cx| {
                cx.emit(crate::terminal::LinkTarget::Path("code.rs".into()));
            });
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(id, preview)| id == &checkout && preview.path() == "code.rs")
    })
    .await;

    // A name that is not a file of this checkout opens nothing, and says
    // nothing: the pane stays on the file it was showing.
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            let terminal = app
                .terminals_state
                .terminals
                .get("link-test")
                .expect("the terminal the path was printed by")
                .view
                .clone();
            terminal.update(cx, |_, cx| {
                cx.emit(crate::terminal::LinkTarget::Path("../outside.rs".into()));
            });
        });
    })
    .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }
    let shown = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .open_document
            .as_ref()
            .map(|(_, preview)| preview.path().to_owned())
    });
    assert_eq!(
        shown.as_deref(),
        Some("code.rs"),
        "a name outside the checkout took the pane off the file it was showing"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
fn long_notices_keep_their_own_dismiss_targets_and_leave_input_alone(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, view) = open(cx, size(px(900.), px(600.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        let focus = window.focused(cx).expect("the terminal has focus");
        let error = format!(
            "Couldn’t read {}\n{}",
            "資料/".repeat(100),
            "details\n".repeat(40)
        );
        let (first, second, third) = view.update(cx, |app, cx| {
            app.push_error(error.as_str(), cx);
            let first = app.interaction.toasts.newest_id().unwrap();
            app.push_info("Copied review", cx);
            let second = app.interaction.toasts.newest_id().unwrap();
            app.push_error(error.as_str(), cx);
            app.push_error("Another failure\n".repeat(40), cx);
            (first, second, app.interaction.toasts.newest_id().unwrap())
        });
        window.render_frame(cx);
        assert!(focus.is_focused(window));
        let stack = window.find("toast-stack").bounds();
        assert!(stack.origin.y >= px(0.) && stack.bottom() <= window.viewport_size().height);
        for (id, role, label) in [
            (first, gpui_kit::Role::Alert, "Dismiss error"),
            (second, gpui_kit::Role::Status, "Dismiss message"),
            (third, gpui_kit::Role::Alert, "Dismiss error"),
        ] {
            let toast = window.find(format!("toast-{id}"));
            assert_eq!(toast.role(), Some(role));
            let message = window.find(format!("toast-message-{id}")).bounds();
            let dismiss = window.find(format!("dismiss-toast-{id}"));
            assert!(dismiss.visible());
            assert_eq!(dismiss.label(), Some(label));
            assert!(message.size.height > px(0.) && message.size.height <= px(54.));
            assert!(message.right() <= dismiss.bounds().origin.x);
            assert!(dismiss.bounds().right() <= toast.bounds().right());
            assert!(dismiss.bounds().size.width >= px(crate::theme::compact::CONTROL_HEIGHT));
        }
        let repeated = format!("{error} ×2");
        assert_eq!(
            window.find(format!("toast-{first}")).label(),
            Some(repeated.as_str())
        );
        window.click(format!("dismiss-toast-{first}"), cx);
        window.render_frame(cx);
        assert!(focus.is_focused(window));
        assert!(window.try_find(format!("toast-{first}")).is_none());
        assert!(window.find(format!("toast-{second}")).visible());
        assert!(window.find(format!("toast-{third}")).visible());

        let target = format!("dismiss-toast-{third}");
        for _ in 0..40 {
            window.focus_next(cx);
            window.render_frame(cx);
            if window.find(target.clone()).focused() == Some(true) {
                break;
            }
        }
        assert_eq!(window.find(target).focused(), Some(true));
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.try_find(format!("toast-{third}")).is_none());
        assert_eq!(
            window.find(format!("dismiss-toast-{second}")).focused(),
            Some(true)
        );
    })
    .unwrap();
    let _ = session.close().wait();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
}

#[gpui_kit::test]
fn long_confirmations_keep_the_decision_and_restore_focus(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, _) = open(cx, size(px(900.), px(600.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);

    let title = format!("Remove “{}” from the panel?", "資料/checkout/".repeat(80));
    let detail = "No files will be deleted.\n".repeat(60);
    let answers = Rc::new(RefCell::new(Vec::new()));
    for cancel in [true, false] {
        cx.update_window(handle, |_, window, cx| {
            let focus = window.focused(cx).expect("the terminal has focus");
            let recorded = answers.clone();
            crate::confirmation::ask(
                window,
                cx,
                title.clone(),
                detail.clone(),
                &[
                    ("Cancel", ButtonVariant::Default),
                    ("Remove from panel", ButtonVariant::Danger),
                ],
                move |choice, _, _| recorded.borrow_mut().push(choice),
            );
            window.render_frame(cx);
            assert!(!focus.is_focused(window));
            let heading = window.find("confirmation-title");
            let body = window.find("confirmation-detail");
            assert_eq!(heading.label(), Some(title.as_str()));
            assert_eq!(body.label(), Some(detail.as_str()));
            assert!(heading.bounds().origin.y >= px(0.));
            assert!(heading.bounds().bottom() <= body.bounds().origin.y);
            let action = ("confirmation-choice", 1usize);
            let button = window.find(action).bounds();
            assert!(body.bounds().bottom() <= button.origin.y);
            assert!(button.bottom() <= window.viewport_size().height);
            assert!(window.find(("confirmation-choice", 0usize)).visible());
            window.scroll(
                "confirmation-detail",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-500.))),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(window.find(action).bounds(), button);
            if cancel {
                window.press("escape", cx);
            } else {
                window.click(action, cx);
            }
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(focus.is_focused(window));
        })
        .unwrap();
        settle(cx, handle);
    }
    assert_eq!(*answers.borrow(), [0, 1]);
    let _ = session.close().wait();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
}

/// A refusal reaches the window's toast stack.
///
/// Through the real window, because that is the whole claim: the terminal view
/// notices, the window hears, and the message lands in the stack the window
/// draws. A test that called the view alone would pass with the sink never wired.
///
/// The refusal is raised rather than provoked. That the view raises one for a
/// keystroke and for a paste, and never quotes what it refused, is proven in
/// the view's own tests; what only a window can prove is the last hop.
#[gpui_kit::test]
fn a_refused_input_reaches_the_window_toast(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, view) = open(cx, size(px(800.), px(600.)), &backend, &session);
    settle(cx, handle);

    let terminal = view
        .read_with(cx, |app, _| app.terminal().cloned())
        .expect("an injected window has one terminal");
    cx.update_window(handle, |_, window, cx| {
        terminal.update(cx, |terminal, cx| {
            terminal.refuse_for_test(
                "A keystroke was not sent",
                &crate::terminal::SessionError::Closing,
                cx,
            )
        });
        window.render_frame(cx);
    })
    .unwrap();

    let message = view.read_with(cx, |app, _| {
        app.interaction.toasts.latest_error().map(str::to_owned)
    });
    assert!(
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("toast-stack").is_some()
        })
        .expect("the test window remains open"),
        "the refusal was not drawn as a toast"
    );
    let _ = session.close().wait();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    let message = message.expect("a refused input said nothing in a toast");
    assert!(
        message.contains("keystroke") && message.contains("closing"),
        "the toast does not say what was refused and why: {message:?}"
    );
}

/// A shell that exits takes its session with it, the way a terminal closes.
///
/// `exit` is how a shell is ended on purpose, and the session that outlives it
/// shows a frozen frame that looks like a hung app — the only way out would be
/// the close button on a row somebody has to go looking for. Legacy closed the
/// session on the same status this window reads, and it did so through the
/// close the person would have pressed: the process is already gone, so the
/// question about stopping a live process never comes up.
///
/// Through the window rather than the session, because that is the whole claim:
/// the session noticing its own exit is already pinned in the session's tests.
#[gpui_kit::test]
fn a_session_whose_shell_exited_is_closed(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "exit 0");
    let (handle, view) = open(cx, size(px(800.), px(600.)), &backend, &session);
    settle(cx, handle);

    let deadline = Instant::now() + PATIENCE;
    while !matches!(session.status().shell, ShellState::Exited { .. }) {
        assert!(Instant::now() < deadline, "the shell never exited");
        std::thread::sleep(POLL);
    }

    // The one call the window's tick makes on every pass.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |app, cx| app.close_exited_terminals(window, cx));
    })
    .expect("the window takes its tick");
    cx.run_until_parked();

    let left = view.read_with(cx, |app, _| {
        (
            app.terminals_state.terminals.len(),
            app.navigation.active_session.is_none(),
            app.interaction.closing_sessions.len(),
        )
    });
    let _ = session.close().wait();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .expect("the window closes");
    cx.run_until_parked();

    assert_eq!(
        left,
        (0, true, 0),
        "a session whose shell exited is still in the window: {} terminals, \
         an active session: {}, {} still closing",
        left.0,
        !left.1,
        left.2
    );
}

/// The app menu's Quit item is offered wherever the focus is.
///
/// The platform draws a menu item as offered when the action is answerable
/// along the focused element's dispatch path, so a workspace with nothing
/// focused — no terminal open, or a window whose focus has gone — has no path
/// to answer from and the item is drawn greyed out, which is a menu that
/// cannot quit the app.
#[gpui_kit::test]
fn the_app_menu_offers_quit_with_nothing_focused(cx: &mut TestAppContext) {
    use super::sidebar_tests::{dispose, open};

    let fixture = open(cx);
    cx.update(crate::menus::install);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(
        !cx.update_window(fixture.handle, |_, window, cx| window.focused(cx).is_some())
            .unwrap(),
        "nothing holds the focus, which is what a workspace with no terminal open is"
    );
    assert!(
        cx.update(|cx| cx.is_action_available(&crate::menus::Quit)),
        "Quit is what the app menu's last item asks about, and it must be answerable"
    );
    dispose(&fixture, cx);
}

#[test]
fn an_app_quit_ends_the_shell_and_leaves_nothing_to_end_twice() {
    let backend = Arc::new(TerminalBackend::default());
    let mut config = TerminalSessionConfig::new(
        next_id(),
        std::env::temp_dir(),
        INITIAL_COLUMNS,
        INITIAL_ROWS,
        Some(PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-c".to_owned(), "sleep 30".to_owned()]);
    config.drain_deadline = Duration::from_millis(500);
    let id = config.id.clone();

    spawn_and_claim(Arc::clone(&backend), config).expect("the shell spawns");

    // `end_shell` is the whole body of the quit handler, so asserting on it
    // asserts that a quit ends the shell, without quitting the test process
    // to find out.
    let report = end_shell()
        .expect("the quit path found a shell")
        .expect("the close sequence reported an error");
    assert_eq!(report.id, id, "the close reported about another shell");

    assert!(
        end_shell().is_none(),
        "a second quit must find nothing left to end"
    );
}

#[test]
fn the_host_answers_from_the_measured_cell_and_the_views_palette() {
    let metrics = Arc::new(Mutex::new(UNMEASURED_CELL));
    let host = host(Arc::clone(&metrics));

    assert_eq!(
        (host.cell_metrics)(),
        UNMEASURED_CELL,
        "a child that asks before the first frame gets the conventional cell"
    );

    *metrics.lock().expect("the measured cell") = CellMetrics {
        width: 8,
        height: 17,
    };
    assert_eq!(
        (host.cell_metrics)(),
        CellMetrics {
            width: 8,
            height: 17
        },
        "the view publishes into the cell the host reads"
    );
    assert_eq!((host.resolve_color)(196), (255, 0, 0));
    for index in 0..=255 {
        assert_eq!(
            (host.resolve_color)(index),
            crate::terminal::xterm_256(index as u8)
        );
    }
    let palette = Palette::default();
    assert_eq!((host.resolve_color)(256), palette.foreground);
    assert_eq!((host.resolve_color)(257), palette.background);
    assert_eq!((host.resolve_color)(258), palette.cursor);
    (host.store_clipboard)("ignored");
}

#[test]
fn the_working_directory_is_the_first_argument_that_is_one() {
    let dir = std::env::temp_dir();
    let args = vec![
        OsString::from("Muster"),
        OsString::from("not-a-directory"),
        dir.clone().into_os_string(),
        std::env::temp_dir().join("also-not-here").into_os_string(),
    ];
    assert_eq!(directory_from(args), Some(dir));
}

#[test]
fn dev_is_an_exact_option_not_a_directory_or_an_inherited_setting() {
    let args = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>();
    for standard in [
        &["--dev"][..],
        &["Muster", "--developer"],
        &["Muster", "--", "--dev"],
        &["Muster", "/path/--dev"],
    ] {
        assert_eq!(launch_profile(args(standard)), Profile::Standard);
    }
    let path = std::env::temp_dir();
    let mut launch = args(&["Muster", "--dev"]);
    launch.push(path.clone().into_os_string());
    assert_eq!(launch_profile(launch.clone()), Profile::Dev);
    assert_eq!(directory_from(launch), Some(path));
    assert_eq!(directory_from(args(&["Muster", "--dev"])), None);
}

#[test]
fn no_argument_at_all_leaves_the_directory_undecided() {
    assert_eq!(
        directory_from([OsString::from("Muster")]),
        None,
        "the program's own name is not a working directory"
    );
    let working = working_directory();
    assert!(
        working.is_absolute() || working == Path::new("."),
        "the shell must start somewhere real, not in a guess"
    );
}

#[gpui_kit::test]
fn restart_from_an_archived_worktree_falls_back_to_home(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (archived, path) = sidebar_tests::add_worktree(&fixture, cx);
    let profile = tempfile::tempdir().unwrap();
    let file = profile.path().join("native-workspace.json");
    let mut state = fixture
        .view
        .read_with(cx, |app, _| app.navigation.persistent_state());
    state.archived_checkout_ids = vec![archived.clone()];
    state.active_checkout_id = None;
    navigation::save(&file, &state).unwrap();
    let restored = restore_navigation_from(&path, Some(profile.path()), Ok(file.clone()));
    assert!(restored.workspace_error.is_none() && restored.errors.is_empty());
    let nav = restored.navigation;
    assert!(nav.archived.contains(&archived));
    assert_eq!(
        nav.active_checkout.as_ref(),
        Some(nav.home.as_ref().unwrap())
    );

    state.active_checkout_id = Some(fixture.checkout.clone());
    navigation::save(&file, &state).unwrap();
    let restored = restore_navigation_from(&path, Some(profile.path()), Ok(file));
    assert_eq!(
        restored.navigation.active_checkout,
        state.active_checkout_id
    );
    assert!(restored.navigation.archived.contains(&archived));
    close(&fixture, cx);
}

#[gpui_kit::test]
fn restart_round_trip_restores_saved_worktree_and_panel_order(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (linked, _) = sidebar_tests::add_worktree(&fixture, cx);
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let launch = tempfile::tempdir().unwrap();
    let file = home.path().join("native-workspace.json");
    let mut nav = Navigation::new();
    for directory in [
        home.path(),
        work.path(),
        fixture.root.as_path(),
        launch.path(),
    ] {
        nav.merge(navigation::open_directory(directory).unwrap(), true);
    }
    let writer = StateWriter::new(file.clone()).unwrap();
    writer.send(nav.persistent_state());
    assert!(nav.select_checkout(&linked));
    nav.panel_layout = PanelLayout::Below;
    nav.sidebar_width = 317.;
    nav.panel_width = 251.;
    nav.column_sidebar_share = 0.42;
    let expected = nav.persistent_state();
    writer.send(expected.clone());
    drop(writer);
    let restored = restore_navigation_from(launch.path(), Some(home.path()), Ok(file));
    assert!(restored.workspace_error.is_none() && restored.errors.is_empty());
    assert_eq!(restored.navigation.persistent_state(), expected);
    assert_eq!(restored.navigation.active_checkout.as_ref(), Some(&linked));
    assert!(restored.navigation.active_session.is_none());
    close(&fixture, cx);
}

#[test]
fn restart_keeps_an_unavailable_root_without_selecting_it() {
    let home = tempfile::tempdir().unwrap();
    let launch = tempfile::tempdir().unwrap();
    let file = home.path().join("native-workspace.json");
    let missing = home.path().canonicalize().unwrap().join("offline");
    let root = missing.to_str().unwrap();
    let state = navigation::NavigationState {
        roots: vec![root.to_owned()],
        active_checkout_id: Some(muster_core::workspace::checkout_id_for_path(root)),
        ..Default::default()
    };
    navigation::save(&file, &state).unwrap();
    let restored = restore_navigation_from(launch.path(), Some(home.path()), Ok(file));
    assert!(restored.workspace_error.is_none());
    assert!(!restored.errors.is_empty());
    let nav = restored.navigation;
    assert!(
        nav.checkout(state.active_checkout_id.as_ref().unwrap())
            .unwrap()
            .is_missing
    );
    assert_eq!(
        nav.active_checkout.as_ref(),
        Some(&nav.repos[2].checkouts[0].id)
    );
    assert_eq!(nav.persistent_state().roots[1], root);
}

#[test]
fn the_filesystem_root_is_not_restored_as_a_workdir() {
    let root = std::env::current_dir()
        .unwrap()
        .ancestors()
        .last()
        .unwrap()
        .to_path_buf();
    let mut nav = Navigation::new();
    let mut errors = Vec::new();
    restore_roots(
        &mut nav,
        &[root.to_string_lossy().into_owned()],
        &mut errors,
    );
    assert!(
        nav.repos.is_empty(),
        "the filesystem root was restored as a workdir: {:?}",
        nav.repos
    );
    assert!(errors.is_empty(), "the root is not a failure: {errors:?}");
}

/// Finishing a selection copies its text automatically, as in Legacy.
///
/// Through the real window, not the view alone: the application opens windows
/// with `gpui_kit::open_window`, which wraps the view in the toolkit root. That
/// root owns the text-selection layer and a global `Cmd+C` binding, so a copy
/// verified without it is a copy nobody can perform.
#[gpui_kit::test]
fn a_drag_in_the_real_window_selects_text_and_copies_it(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "printf selection-text; cat");
    let (handle, _window) = open(cx, size(px(800.), px(600.)), &backend, &session);
    settle(cx, handle);
    assert!(
        wait_for_grid(&session, 't'),
        "the child never drew the text to select"
    );

    let mut cx = VisualTestContext::from_window(handle, cx);
    cx.update(|window, _| window.activate_window());
    cx.write_to_clipboard(ClipboardItem::new_string("previous clipboard".to_owned()));
    // Start on the first row beneath the title bar: the bar is 32px tall, and
    // a drag that starts on it moves the window rather than selecting.
    cx.simulate_mouse_down(
        gpui_kit::point(px(4.), px(40.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_move(
        gpui_kit::point(px(300.), px(500.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_up(
        gpui_kit::point(px(300.), px(500.)),
        MouseButton::Left,
        Default::default(),
    );

    let selected = session
        .snapshot()
        .selection
        .expect("the drag selected nothing");
    assert!(
        selected.contains("selection-text"),
        "selected: {selected:?}"
    );

    // No keyboard shortcut: releasing the mouse must copy the selection.
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("the clipboard holds the selection");
    assert_eq!(copied, selected, "the clipboard is the selection");

    cx.simulate_click(gpui_kit::point(px(100.), px(80.)), Default::default());
    assert!(
        session.snapshot().selection.is_none(),
        "a plain click clears selection"
    );
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(selected.as_str()),
        "clearing a selection must not erase the clipboard"
    );

    let _ = session.close().wait();
}

/// A file's header row is its collapse control, the way the chevron beside it is.
///
/// The pointer is placed on the path, which is the part of the row that is not a
/// control, so the gesture has to be the row's own. Clicking opens the file's
/// diff — the line it holds is on screen and the window has asked Git for it —
/// and clicking again closes it and forgets the read, which is what closing a
/// file means everywhere else in the change set.
#[gpui_kit::test]
fn the_whole_diff_header_row_opens_and_closes_its_file(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use std::process::Command;

    let fixture = open_git(cx);
    let tracked = fixture.root.join("main.rs");
    std::fs::write(&tracked, "fn main() {}\n").unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&fixture.root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["add", "main.rs"]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "-m",
        "add a file",
    ]);
    std::fs::write(&tracked, "fn main() {\n    let x = 1;\n}\n").unwrap();

    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let key = (fixture.checkout.clone(), "main.rs".to_owned());

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-main.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let opened = fixture.view.read_with(cx, |app, _| {
        app.diff_pane.expanded_diffs.contains(&key) && app.files_panel.git_diff.contains_key(&key)
    });
    assert!(opened, "a click on the row reads the file's diff");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("diff-file-main.rs").visible(),
            "the row is still there once it is open"
        );
        window.click("diff-file-main.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let closed = fixture
        .view
        .read_with(cx, |app, _| !app.diff_pane.expanded_diffs.contains(&key));
    assert!(closed, "clicking the open row closes it again");
    close(&fixture, cx);
}

/// A diff's file header is Legacy's row: the letter that says what Git did,
/// then the path, then the counts, on one line.
///
/// The columns are read off the drawn bounds rather than off the markup. What
/// draws the type is pinned elsewhere and not here: the face is the theme's
/// (see `theme::tests`), and an absolute glyph width is not a stable thing to
/// assert here — the bundled faces are added by the test that needs them, so
/// the advance a run resolves to depends on the ambient font state.
#[gpui_kit::test]
fn a_diff_header_names_the_file_the_way_legacy_orders_its_columns(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use std::process::Command;

    let fixture = open_git(cx);
    let tracked = fixture.root.join("main.rs");
    std::fs::write(&tracked, "fn main() {}\n").unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&fixture.root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["add", "main.rs"]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "-m",
        "add a file",
    ]);
    std::fs::write(&tracked, "fn main() {\n    let x = 1;\n}\n").unwrap();

    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, _| {
        let letter = window.find("diff-status-main.rs").bounds();
        let path = window.find("diff-path-main.rs").bounds();
        assert!(
            (letter.center().y - path.center().y).abs() <= px(1.),
            "the letter and the path are one row"
        );
        assert!(
            letter.origin.x < path.origin.x,
            "the letter comes before the path"
        );
        assert!(
            letter.right() < path.right(),
            "the path is the row's long half and keeps its room"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A patch that arrives with its files in another order keeps the reader's
/// place.
///
/// The reader's place is a file's own name and the source line it shows: the
/// place of a file in the list is not the file, and a patch that reorders its
/// files renumbers them.
#[gpui_kit::test]
fn a_patch_that_reorders_its_files_keeps_the_readers_place(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffSide, DiffState};

    let first =
        DiffFile::parse("--- a/first.txt\n+++ b/first.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+ONE\n")
            .unwrap()
            .remove(0);
    let second = DiffFile::parse(
        "--- a/second.txt\n+++ b/second.txt\n@@ -1,2 +1,2 @@\n three\n-three\n+THREE\n",
    )
    .unwrap()
    .remove(0);
    let state = cx.new(|cx| DiffState::new([first.clone(), second.clone()], cx));
    state.update(cx, |state, cx| {
        // The reader is on the second file's first line.
        state.scroll_to_line(
            DiffLinePosition::new("second.txt", DiffSide::Modified, 1),
            cx,
        );
        assert_eq!(
            state.scroll_top_position_for_test(),
            Some(DiffLinePosition::new("second.txt", DiffSide::Modified, 1)),
            "the reader is on the second file's first line"
        );
        // The patch arrives with its files in the other order.
        state.set_files([second.clone(), first], cx);
        // The reader is still on the second file's first line, which is now
        // the first file of the patch.
        assert_eq!(
            state.scroll_top_position_for_test(),
            Some(DiffLinePosition::new("second.txt", DiffSide::Modified, 1)),
            "the reader is still on the second file's first line"
        );
        // The other file is dropped, and the reader is still on the line they
        // were reading.
        state.set_files([second], cx);
        assert_eq!(
            state.scroll_top_position_for_test(),
            Some(DiffLinePosition::new("second.txt", DiffSide::Modified, 1)),
            "the reader is still on the second file's first line"
        );
    });
}

/// A newer patch of the same file keeps the reader on the same source line.
///
/// The reader's place is the source line the row shows and not the row's place
/// in the file: a patch that supplies a different window of the same file
/// renumbers the rows of that file and leaves the source lines where they
/// were.
#[gpui_kit::test]
fn a_newer_patch_keeps_the_reader_on_the_same_source_line(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffSide, DiffState};

    let narrow = DiffFile::parse(
        "--- a/review.txt\n+++ b/review.txt\n@@ -10,3 +10,3 @@\n keep\n-old\n+new\n keep\n",
    )
    .unwrap()
    .remove(0);
    let wide = DiffFile::parse(
        "--- a/review.txt\n+++ b/review.txt\n@@ -9,5 +9,5 @@\n keep\n keep\n-old\n+new\n keep\n keep\n",
    )
    .unwrap()
    .remove(0);
    let state = cx.new(|cx| DiffState::new([narrow], cx));
    state.update(cx, |state, cx| {
        // The reader is on the changed line, which is the eleventh.
        state.scroll_to_line(
            DiffLinePosition::new("review.txt", DiffSide::Modified, 11),
            cx,
        );
        assert_eq!(
            state.scroll_top_position_for_test(),
            Some(DiffLinePosition::new("review.txt", DiffSide::Modified, 11)),
            "the reader is on the changed line"
        );
        // The newer patch supplies a wider window of the same file.
        state.set_files([wide], cx);
        // The reader is still on the changed line, which is the eleventh
        // there too.
        assert_eq!(
            state.scroll_top_position_for_test(),
            Some(DiffLinePosition::new("review.txt", DiffSide::Modified, 11)),
            "the reader is still on the changed line"
        );
    });
}

/// A repository with changed files, each with a patch longer than a pane.
///
/// The patch of a file is read when the file is opened, so a test about what
/// the diff does with one needs a patch that is longer than the window: a
/// patch that fits is a patch nobody scrolls.
fn changed_files(cx: &mut TestAppContext, names: &[&str]) -> GitFixture {
    use std::process::Command;

    let fixture = open_git(cx);
    let lines = |changed: bool| {
        (0..60)
            .map(|i| {
                if changed {
                    format!("fn f{i}() {{ let x = 1; }}\n")
                } else {
                    format!("fn f{i}() {{}}\n")
                }
            })
            .collect::<String>()
    };
    for name in names {
        std::fs::write(fixture.root.join(name), lines(false)).unwrap();
    }
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&fixture.root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["add", "."]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "-m",
        "add a file",
    ]);
    for name in names {
        std::fs::write(fixture.root.join(name), lines(true)).unwrap();
    }
    fixture
}

/// Where a row of the diff is drawn, if it is drawn at all.
fn diff_row(
    cx: &mut TestAppContext,
    fixture: &GitFixture,
    id: &'static str,
) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
    cx.update_window(fixture.handle, move |_, window, _| {
        window.try_find(id).map(|row| row.bounds())
    })
    .unwrap()
}

/// Scroll the diff by a wheel over it, which is what a person does.
fn scroll_diff(cx: &mut TestAppContext, fixture: &GitFixture, pixels: f32) {
    scroll_diff_at(cx, fixture, pixels, px(400.))
}

/// Scroll the diff by a wheel over a point of the pane.
fn scroll_diff_at(cx: &mut TestAppContext, fixture: &GitFixture, pixels: f32, y: gpui_kit::Pixels) {
    use gpui_kit::{point, InputEvent};

    cx.update_window(fixture.handle, |_, window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: point(px(500.), y),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(pixels))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    })
    .unwrap();
}

/// Scroll the diff until the row named is on screen, and say where it is.
///
/// The row is looked for away from the edges of the window, so a click on it
/// lands on it.
fn scroll_diff_to(
    cx: &mut TestAppContext,
    fixture: &GitFixture,
    id: &'static str,
) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
    for _ in 0..120 {
        let bounds = diff_row(cx, fixture, id);
        if let Some(bounds) = bounds {
            let viewport = cx
                .update_window(fixture.handle, |_, window, _| window.viewport_size())
                .unwrap();
            let center = bounds.center().y;
            if center > viewport.height / 4. && center < viewport.height * 3. / 4. {
                return Some(bounds);
            }
        }
        scroll_diff(cx, fixture, -60.);
    }
    None
}

/// The header of the file being read stays at the top of the pane.
///
/// A patch can be longer than the pane, and the header is what says which file
/// the lines under it belong to. It is pinned over the rows that scroll under
/// it, and the pinned row is the same row: the same letter, the same path and
/// the same counts.
#[gpui_kit::test]
fn the_header_of_the_file_being_read_stays_at_the_top(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs", "b.rs"]);
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    // The file is opened, and its patch is read.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-a.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    let header = diff_row(cx, &fixture, "diff-file-a.rs")
        .expect("the file's header is drawn where the file is opened");

    // The reader scrolls down the file, and the header stays at the top of the
    // pane while the rows of the file go under it.
    scroll_diff(cx, &fixture, -400.);
    let pinned = diff_row(cx, &fixture, "diff-pinned-file-a.rs")
        .expect("the header of the file being read is pinned at the top");
    assert!(diff_row(cx, &fixture, "diff-pinned-open-file-a.rs").is_some());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("diff-pinned-copy-path-a.rs", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("a.rs")
        );
        assert!(fixture
            .view
            .read(cx)
            .diff_pane
            .expanded_diffs
            .contains(&(fixture.checkout.clone(), "a.rs".into())));
    })
    .unwrap();
    assert_eq!(
        pinned.origin.y, header.origin.y,
        "the pinned header is where the header was: {pinned:?} against {header:?}"
    );
    assert!(
        diff_row(cx, &fixture, "diff-file-a.rs").is_none(),
        "the header in the list has scrolled away under the pinned one"
    );
    close(&fixture, cx);
}

/// The pinned header steps aside for the next one.
///
/// The next file's header is on its way up to the top of the pane. The pinned
/// header is lifted by the room the next one takes, so the next header is
/// never masked by it, and the pinned header never takes the next header's
/// click.
#[gpui_kit::test]
fn the_pinned_header_steps_aside_for_the_next_header(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs", "b.rs", "c.rs"]);
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    // The second file is opened first, while every header is on screen: there
    // are then rows under its header, and it can reach the top of the pane.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-b.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // The first file is opened, and its patch is read.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-a.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    let top = diff_row(cx, &fixture, "diff-file-a.rs")
        .expect("the header is at the top of the pane")
        .origin
        .y;

    // The reader scrolls to the next header, and the pinned header gives it
    // the room it takes.
    for _ in 0..2000 {
        scroll_diff(cx, &fixture, -5.);
        let Some(next) = diff_row(cx, &fixture, "diff-file-b.rs") else {
            continue;
        };
        if let Some(pinned) = diff_row(cx, &fixture, "diff-pinned-file-a.rs") {
            assert!(
                pinned.bottom() <= next.origin.y,
                "the pinned header does not cover the next one: {pinned:?} against {next:?}"
            );
        }
        if next.origin.y <= top {
            break;
        }
    }
    assert!(
        diff_row(cx, &fixture, "diff-pinned-file-b.rs").is_some(),
        "the next header took the top of the pane"
    );
    close(&fixture, cx);
}

/// The pinned header is over the rows that scroll under it.
///
/// The copy at the top of the pane is drawn over the rows, so the pointer over
/// it is over the copy: the wheel there scrolls the patch, and the row is the
/// file's collapse control.
#[gpui_kit::test]
fn the_pinned_header_scrolls_the_patch_and_folds_its_file(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs", "b.rs"]);
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-a.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();

    // The reader scrolls down the file, and the header is pinned over the rows
    // that go under it.
    scroll_diff(cx, &fixture, -400.);
    let pinned = diff_row(cx, &fixture, "diff-pinned-file-a.rs")
        .expect("the header of the file being read is pinned at the top");

    // The wheel over the pinned header scrolls the patch: the copy is drawn
    // over the rows, but it does not take the wheel.
    scroll_diff_at(cx, &fixture, 400., pinned.center().y);
    assert!(
        diff_row(cx, &fixture, "diff-file-a.rs").is_some(),
        "the wheel over the pinned header scrolls the patch"
    );

    // The pinned header is the file's collapse control, like the row in the
    // list is.
    scroll_diff(cx, &fixture, -400.);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-pinned-file-a.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let folded = fixture.view.read_with(cx, |app, _| {
        !app.diff_pane
            .expanded_diffs
            .contains(&(fixture.checkout.clone(), "a.rs".to_owned()))
    });
    assert!(folded, "the pinned header folds the file it names");
    close(&fixture, cx);
}

#[gpui_kit::test]
fn viewed_refresh_preserves_waiting_order_and_running_reads(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs", "b.rs", "c.rs"]);
    fixture.view.update(cx, |app, _| {
        let id = &fixture.checkout;
        app.diff_pane.open_diff = Some((id.clone(), None));
        for path in ["a.rs", "b.rs", "c.rs"] {
            app.navigation.viewed_diffs.push(navigation::ViewedDiff {
                checkout_id: id.clone(),
                path: path.to_owned(),
                origin: app.diff_pane.diff_origin.clone(),
                revision: "0123456789abcdef".into(),
            });
        }
        app.refresh_viewed(id);
        let first = app.diff_pane.verify_viewed.pop_front().unwrap();
        app.files_panel.git_diff_request.insert(first.clone(), 42);
        app.diff_pane
            .prune_diff_cache(&mut app.files_panel, &app.navigation.viewed_diffs);
        app.refresh_viewed(id);
        assert_eq!(app.files_panel.git_diff_request.get(&first), Some(&42));
        assert_eq!(app.diff_pane.verify_viewed.len(), 2);
        app.files_panel.git_diff_request.remove(&first);
        app.refresh_viewed(id);
        let paths: Vec<_> = app
            .diff_pane
            .verify_viewed
            .iter()
            .map(|(_, path)| path.as_str())
            .collect();
        assert_eq!(paths, ["b.rs", "c.rs", "a.rs"]);
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
fn viewed_tracks_the_diff_not_the_fold(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs"]);
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(fixture.handle, |_, window, cx| {
            for _ in 0..3 {
                window.render_frame(cx);
            }
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let state = |cx: &mut TestAppContext| {
        fixture.view.read_with(cx, |app, _| {
            let key = (fixture.checkout.clone(), "a.rs".to_owned());
            (
                app.navigation.viewed_diffs.len(),
                app.diff_pane.expanded_diffs.contains(&key),
            )
        })
    };
    click(cx, "diff-file-a.rs");
    let key = (fixture.checkout.clone(), "a.rs".to_owned());
    let visible = fixture.view.update(cx, |app, _| {
        std::mem::take(&mut app.files_panel.git_diff.get_mut(&key).unwrap().revision)
    });
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (0, true), "a failed mark must not fold the file");
    fixture.view.update(cx, |app, _| {
        app.files_panel
            .git_diff
            .get_mut(&key)
            .unwrap()
            .revision
            .clone_from(&visible);
        app.files_panel.git_diff_request.insert(key.clone(), 42);
    });
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (1, false));
    fixture.view.update(cx, |app, cx| {
        assert_eq!(app.navigation.viewed_diffs[0].revision, visible);
        assert_eq!(app.files_panel.git_diff_request.remove(&key), Some(42));
        assert!(!app.accept_viewed_revision(&key, Ok("changed"), cx));
    });
    assert_eq!(state(cx), (0, false));
    click(cx, "diff-file-a.rs");
    click(cx, "diff-file-a.rs");
    assert_eq!(state(cx), (0, false));
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (1, false));
    click(cx, "diff-file-a.rs");
    assert_eq!(state(cx), (1, true));
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (0, true));
    scroll_diff(cx, &fixture, -400.);
    click(cx, "diff-pinned-viewed-a.rs");
    assert_eq!(state(cx), (1, false));
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (0, true));
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (1, false));

    fixture.view.update(cx, |app, cx| {
        let saved = app.navigation.persistent_state();
        let profile = tempfile::tempdir().unwrap();
        let file = profile.path().join("native-workspace.json");
        navigation::save_snapshot(&file, &saved).unwrap();
        let restored = restore_navigation_from(&fixture.root, None, Ok(file));
        assert!(restored.workspace_error.is_none());
        assert_eq!(restored.navigation.viewed_diffs, saved.viewed_diffs);
        app.navigation.viewed_diffs = restored.navigation.viewed_diffs;
        let other = ("checkout:/different".to_string(), "a.rs".to_string());
        assert!(app.viewed_index(&other).is_none());
        app.set_diff_origin(navigation::DiffOrigin::WorkingTree, cx);
    });
    cx.run_until_parked();
    click(cx, "diff-viewed-a.rs");
    assert_eq!(state(cx), (2, false));
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(navigation::DiffOrigin::DefaultBranch, cx);
    });
    cx.run_until_parked();
    assert_eq!(state(cx), (2, false));

    let path = fixture.root.join("a.rs");
    let changed = std::fs::read_to_string(&path)
        .unwrap()
        .replace("= 1", "= 2");
    std::fs::write(path, changed).unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.run_until_parked();
    assert_eq!(state(cx), (1, false));
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.viewed_diffs[0].origin,
            navigation::DiffOrigin::WorkingTree
        );
    });
    close(&fixture, cx);
}

/// Opening a file's diff does not move what the reader was reading.
///
/// The patch of the file that is opened lands in the list under the reader, and
/// the list used to be reset by it: the diff went back to its first row, so
/// the file that was being read was gone and the reader had to find it again.
#[gpui_kit::test]
fn opening_a_file_does_not_move_the_reader(cx: &mut TestAppContext) {
    let fixture = changed_files(cx, &["a.rs", "b.rs", "c.rs"]);
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    // The first and the last file are opened, and their patches are read. The
    // last one is opened first: its rows land below the header the reader is
    // about to open, and the reader's place is between the two.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("diff-file-c.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
        window.click("diff-file-a.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();

    // The reader is on the next file's header, which is where they open it.
    let header = scroll_diff_to(cx, &fixture, "diff-file-b.rs")
        .expect("the next file's header is on screen");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-file-b.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    let after = diff_row(cx, &fixture, "diff-file-b.rs")
        .expect("the header the reader was on is still on screen");
    assert_eq!(
        after.origin.y, header.origin.y,
        "the header the reader was on is still where it was: {after:?} against {header:?}"
    );
    assert!(
        diff_row(cx, &fixture, "diff-file-a.rs").is_none(),
        "the diff did not go back to the top of the list"
    );
    close(&fixture, cx);
}

/// The diff pane is the pane's width, and its header is a row in it.
///
/// The toolkit lays a diff out at its longest line and scrolls sideways to reach
/// the rest, which takes the header with it: the letter, the path and the counts
/// are the answer to "what changed", and they leave with the code they name. A
/// line that wraps costs a wrapped row instead, and the header keeps its
/// columns — the path shortened to the room between the letter and the counts.
#[gpui_kit::test]
fn a_long_diff_line_leaves_the_header_in_the_pane(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use std::process::Command;

    let fixture = open_git(cx);
    let path = format!(
        "src/{}a-file-with-a-really-long-name-here.rs",
        "a-directory-with-a-long-name/".repeat(3)
    );
    let long_line = format!("fn main() {{ let a = \"{}\"; }}\n", "x".repeat(400));
    std::fs::create_dir_all(fixture.root.join(&path).parent().unwrap()).unwrap();
    std::fs::write(fixture.root.join(&path), "fn main() {}\n").unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&fixture.root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["add", "."]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "-m",
        "add a file",
    ]);
    std::fs::write(fixture.root.join(&path), long_line).unwrap();

    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    // The file is opened, because a collapsed file draws its header and nothing
    // else: the line that makes the pane wide has to be on screen for the pane
    // to be measured against it.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click(format!("diff-file-{path}"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        fixture.view.read_with(cx, |app, _| app
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), path.clone()))),
        "the click read the file's diff"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..4 {
            window.render_frame(cx);
        }
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, _| {
        let row = window.find(format!("diff-file-{path}")).bounds();
        // The pane's own edge: its title row wears 12 pixels of padding, so the
        // close button's right edge plus that padding is where the pane ends.
        let pane = window.find("close-diff").bounds().right() + px(12.);
        assert!(
            row.right() <= pane,
            "a header row is the pane's width: {row:?} runs past {pane}"
        );
        let name = window.find(format!("diff-path-{path}")).bounds();
        let whole = crate::app::measured_width(
            &mut std::collections::HashMap::new(),
            window,
            &path,
            crate::diff::DIFF_CHROME_PX,
        );
        assert!(
            name.size.width < px(whole),
            "and a path too long for it is shortened to fit: {} of {whole}",
            name.size.width
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn an_added_image_opens_in_the_diff_and_releases_on_collapse(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    let fixture = open_git(cx);
    image::RgbaImage::new(8, 6)
        .save(fixture.root.join("logo.png"))
        .unwrap();
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-file-logo.png", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let bounds = window.find("diff-picture-0").bounds();
        assert!(bounds.size.width > gpui_kit::px(100.) && bounds.size.height > gpui_kit::px(100.));
        window.click("image-actual", cx);
        window.render_frame(cx);
        window.click("image-in", cx);
        window.render_frame(cx);
        window.click("image-fullscreen", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
    let key = (fixture.checkout.clone(), "logo.png".to_owned());
    let image_id = |cx: &mut TestAppContext| {
        fixture
            .view
            .read_with(cx, |app, _| app.files_panel.diff_images[&key].entity_id())
    };
    let original = image_id(cx);
    fixture.view.update(cx, |app, cx| {
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.run_until_parked();
    assert_eq!(image_id(cx), original);
    image::RgbaImage::new(9, 6)
        .save(fixture.root.join("logo.png"))
        .unwrap();
    fixture.view.update(cx, |app, cx| {
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.run_until_parked();
    assert_ne!(image_id(cx), original);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("image-fit", cx);
        window.render_frame(cx);
        window.click("diff-file-logo.png", cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture
        .view
        .read_with(cx, |app, _| assert!(app.files_panel.diff_images.is_empty()));
    close(&fixture, cx);
}

/// A notice is read where the change is, so it is read at the size of the code.
///
/// The toolkit's diff refines its own root down to the chrome size, so a notice
/// that names no size of its own is drawn smaller than the code it stands in
/// for — which is the opposite of what a sentence about a change should do in a
/// pane full of 16px code. Both boxes are read off drawn rectangles in one
/// window: the notice, and the header's path, which is the chrome size on
/// purpose.
#[gpui_kit::test]
fn a_diff_notice_reads_at_the_size_of_the_code(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use std::process::Command;

    let fixture = open_git(cx);
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&fixture.root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    std::fs::write(fixture.root.join("main.rs"), "fn main() {}\n").unwrap();
    git(&["add", "main.rs"]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "-m",
        "add a file",
    ]);
    // A symlink is a change with no text in it, so it opens as a notice.
    std::os::unix::fs::symlink("main.rs", fixture.root.join("link.rs")).unwrap();

    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.open_changes(&fixture.checkout, None, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-file-link.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let notice = window.find("diff-notice-text-link.rs").bounds();
        let path = window.find("diff-path-link.rs").bounds();
        assert!(
            notice.size.height > path.size.height,
            "the notice reads at the code's size rather than the chrome's: \
             {} against {}",
            notice.size.height,
            path.size.height
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The panels are the window's, at every size the window is.
///
/// A panel that draws itself at the width a drag last ended on leaves the rest
/// of its slot bare when the window is resized under it: the group rescales its
/// slots, the remembered width does not move, and what is left is a band of
/// background with a panel that stopped short of the edge. The same window is
/// measured at four sizes here, and the panels have to reach both edges at
/// every one of them.
#[gpui_kit::test]
fn the_workspace_panels_reach_both_edges_of_every_window_size(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};

    let fixture = open_git(cx);
    for wanted in [
        size(px(1280.), px(800.)),
        size(px(1600.), px(1000.)),
        size(px(1000.), px(700.)),
        size(px(1400.), px(900.)),
    ] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.resize(wanted);
            window.bounds_changed(cx);
        })
        .expect("the window takes its new size");
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let viewport = window.viewport_size();
            let sidebar = window.find("navigation-panel").bounds();
            let inspector = window.find("inspector-panel").bounds();
            assert_eq!(
                sidebar.origin.x,
                px(0.),
                "at {wanted:?} the sidebar starts at {:?}",
                sidebar.origin.x
            );
            assert_eq!(
                inspector.right(),
                viewport.width,
                "at {wanted:?} the inspector ends at {:?} of a {viewport:?} window",
                inspector.right()
            );
        })
        .expect("the window lays out");
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
fn material_changes_preserve_panel_bounds(cx: &mut TestAppContext) {
    use crate::material::Material;
    let fixture = open_git(cx);
    let measure = |material: Material, cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture
                .view
                .update(cx, |app, cx| material.apply(app, window, cx));
            window.render_frame(cx);
            window.render_frame(cx);
            assert_eq!(fixture.view.read(cx).frame.material, material);
            ["navigation-panel", "inspector-panel"].map(|id| window.find(id).bounds())
        })
        .unwrap()
    };
    let before = measure(Material::Graphite, cx);
    assert_eq!(measure(Material::Glass, cx), before);
    assert_eq!(measure(Material::Graphite, cx), before);
    close(&fixture, cx);
}

#[gpui_kit::test]
fn accessibility_and_user_overrides_do_not_replace_each_other(cx: &mut TestAppContext) {
    use crate::material::Material;
    use muster_core::settings::{AppearanceSettings, PanelAppearance};

    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let mut request = AppearanceSettings {
                mode: PanelAppearance::Glass,
                terminal_opacity: 92,
                ..Default::default()
            };
            Material::Graphite.apply(app, window, cx);
            app.apply_appearance(request, window, cx);
            assert_eq!(app.frame.material, Material::Graphite);
            let solid = crate::theme::Roles::of(cx);
            assert_eq!(solid.surface_raised.a, 1.);
            Material::Glass.apply(app, window, cx);
            assert_eq!(app.frame.material, Material::Glass);
            assert!(crate::theme::Roles::of(cx).surface_raised.a < 1.);
            request.mode = PanelAppearance::Graphite;
            app.apply_appearance(request, window, cx);
            Material::Graphite.apply(app, window, cx);
            Material::Glass.apply(app, window, cx);
            assert_eq!(app.frame.material, Material::Graphite);
            assert_eq!(
                crate::theme::Roles::of(cx).surface_raised,
                solid.surface_raised
            );
            assert_eq!(app.frame.appearance, request);
            request.mode = PanelAppearance::Automatic;
            app.apply_appearance(request, window, cx);
            assert_eq!(app.frame.material, Material::Glass);
            assert_eq!(app.frame.appearance.terminal_opacity, 92);
        });
    })
    .unwrap();
    close(&fixture, cx);
}

/// Inspect the accessibility tree produced by GPUI, not just the element IDs
/// surfaced by the test harness. This never requires macOS automation access.
pub(super) fn accessibility_nodes(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
) -> serde_json::Map<String, serde_json::Value> {
    settle(cx, handle);
    let tree = cx
        .update_window(handle, |_, window, _| {
            assert!(window.is_a11y_active());
            window
                .debug_a11y_tree_json()
                .expect("an activated window publishes a tree")
        })
        .unwrap();
    let mut tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    std::mem::take(tree["nodes"].as_object_mut().expect("accessibility nodes"))
}

#[gpui_kit::test]
fn accessibility_tracks_panel_visibility_and_the_selected_inspector(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let handle = fixture.handle;
    VisualTestContext::from_window(handle, cx).simulate_accessibility_activation();
    for (action, selected) in [(None, "Files"), (Some("inspector-changes"), "Changes")] {
        if let Some(id) = action {
            cx.update_window(handle, |_, window, cx| window.click(id, cx))
                .unwrap();
        }
        let nodes = accessibility_nodes(cx, handle);
        let button = |name: &str| {
            nodes
                .values()
                .map(|node| &node["aria"])
                .find(|aria| aria["label"] == name)
                .unwrap_or_else(|| {
                    panic!(
                        "missing {name} in {:?}",
                        nodes
                            .values()
                            .filter_map(|node| node["aria"]["label"].as_str())
                            .collect::<Vec<_>>()
                    )
                })
        };
        for name in ["Files", "Changes"] {
            assert_eq!(
                button(name)["selected"],
                name == selected,
                "{name}: selected {selected}"
            );
        }
        for name in [
            "Open command palette",
            "Settings",
            "Hide panels",
            "Move Files and Changes below the sidebar",
            "Hide Files and Changes",
        ] {
            assert_eq!(button(name)["role"], "Button", "{name}");
        }
    }
    cx.update_window(handle, |_, window, cx| window.click("toggle-panels", cx))
        .unwrap();
    let nodes = accessibility_nodes(cx, handle);
    assert!(!nodes
        .values()
        .any(|node| node["aria"]["label"] == "Hide Files and Changes"));
    assert!(nodes
        .values()
        .any(|node| node["aria"]["label"] == "Show panels" && node["aria"]["expanded"] == false));
    close(&fixture, cx);
}

fn mounted_grid(
    view: &Entity<TerminalWindow>,
    cx: &mut TestAppContext,
) -> (gpui_kit::EntityId, (u16, u16)) {
    view.read_with(cx, |app, cx| {
        let terminal = app.terminal().unwrap();
        (terminal.entity_id(), terminal.read(cx).applied_size())
    })
}

#[gpui_kit::test]
fn hidden_window_reports_new_terminal_output_after_restoring(cx: &mut TestAppContext) {
    use gpui_kit::WindowVisibility;
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "read -r start; printf 'resumed#'; exec cat");
    let (handle, view) = open(cx, size(px(1120.), px(720.)), &backend, &session);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| app.frame.observe_visibility(window, cx));
    })
    .unwrap();
    settle(cx, handle);
    let before = mounted_grid(&view, cx);
    VisualTestContext::from_window(handle, cx).simulate_accessibility_activation();
    cx.simulate_window_visibility_change(handle, WindowVisibility::Hidden);
    assert!(!view.read_with(cx, |app, _| app.frame.visible));
    session.send_text("start\n").unwrap();
    assert!(
        wait_for_grid(&session, '#'),
        "the hidden PTY stopped draining"
    );
    cx.simulate_window_visibility_change(handle, WindowVisibility::Visible);
    assert!(view.read_with(cx, |app, _| app.frame.visible));
    let nodes = accessibility_nodes(cx, handle);
    assert!(nodes.values().any(|node| node["aria"]["role"] == "TextRun"
        && node["aria"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("resumed#"))));
    assert_eq!(mounted_grid(&view, cx), before);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    session.close().wait().unwrap();
}

#[gpui_kit::test]
fn interface_scale_keeps_the_mounted_grid_independent(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "exec cat");
    let (handle, view) = open(cx, size(px(1120.), px(720.)), &backend, &session);
    settle(cx, handle);
    let before = mounted_grid(&view, cx);
    for ui in [11., 20., 14.] {
        let mut preferences = muster_core::settings::AppSettings::default();
        preferences.ui.font_size = ui;
        cx.update(|cx| crate::theme::install_fonts(cx, &preferences));
        settle(cx, handle);
        cx.update_window(handle, |_, window, _| {
            assert_eq!(window.rem_size(), px(ui as f32));
        })
        .unwrap();
        assert_eq!(mounted_grid(&view, cx), before);
    }
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    let _ = session.close().wait();
}

#[gpui_kit::test]
fn a_late_accessibility_activation_and_scale_changes_keep_the_same_terminal(
    cx: &mut TestAppContext,
) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "printf 'Atlas 界'; exec cat");
    let (handle, view) = open(cx, size(px(1120.), px(720.)), &backend, &session);
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    settle(cx, handle);
    assert!(wait_for_grid(&session, '界'));
    let before = mounted_grid(&view, cx);
    VisualTestContext::from_window(handle, cx).simulate_accessibility_activation();
    for scale in [1., 1.25, 1.5, 2., 1.] {
        cx.simulate_window_scale_factor_change(handle, scale);
        let nodes = accessibility_nodes(cx, handle);
        let terminal = nodes
            .values()
            .find(|node| {
                node["aria"]["role"] == "MultilineTextInput" && node["aria"]["label"] == "Terminal"
            })
            .expect("terminal input");
        let children = terminal["children"].as_array().unwrap();
        assert!(children.iter().any(|child| {
            let aria = &nodes[child.as_str().unwrap()]["aria"];
            aria["role"] == "TextRun"
                && aria["value"]
                    .as_str()
                    .is_some_and(|text| text.contains("Atlas 界"))
        }));
        assert_eq!(mounted_grid(&view, cx), before);
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(window.scale_factor(), scale);
            assert!(view
                .read(cx)
                .terminal()
                .unwrap()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window));
        })
        .unwrap();
    }
    cx.update_window(handle, |_, window, cx| window.press("z", cx))
        .unwrap();
    assert!(wait_for_grid(&session, 'z'));
    let nodes = accessibility_nodes(cx, handle);
    assert!(nodes.values().any(|node| node["aria"]["role"] == "TextRun"
        && node["aria"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("Atlas 界z"))));
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    session.close().wait().unwrap();
}

#[gpui_kit::test]
fn material_changes_preserve_the_live_terminal_grid(cx: &mut TestAppContext) {
    use crate::material::Material;
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, view) = open(cx, size(px(1200.), px(800.)), &backend, &session);
    settle(cx, handle);
    let before = mounted_grid(&view, cx);
    for material in [Material::Glass, Material::Graphite] {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |app, cx| material.apply(app, window, cx));
        })
        .unwrap();
        settle(cx, handle);
        assert_eq!(mounted_grid(&view, cx), before);
    }
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    session.close().wait().unwrap();
}

#[gpui_kit::test]
fn chrome_search_actions_open_and_release_the_palette(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for (width, action) in [(900., "titlebar-commands"), (1280., "inspector-find-files")] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.resize(size(px(width), px(600.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            window.click(action, cx);
        })
        .unwrap();
        settle(cx, fixture.handle);
        cx.update_window(fixture.handle, |_, window, cx| {
            assert!(window.has_active_dialog(cx), "{action}");
            assert!(window.find("command").visible());
            window.press("escape", cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        settle(cx, fixture.handle);
    }
    close(&fixture, cx);
}

/// The Files and Changes panel can be moved under the sidebar.
///
/// The window has two shapes: the sidebar and the Files panel side by side, or
/// one column with the Files panel under the sidebar. The button in the Files
/// panel's own header is the way between them, and the workspace file keeps
/// the shape the window was left in.
#[gpui_kit::test]
fn the_files_panel_can_be_moved_under_the_sidebar(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        assert!(
            inspector.origin.x >= sidebar.right(),
            "the panel starts beside the sidebar: {inspector:?} against {sidebar:?}"
        );
        let button = window.find("inspector-layout").bounds();
        assert!(
            button.right() > inspector.center().x && button.right() <= inspector.right(),
            "the button is at the right of the panel's own header: {button:?} against {inspector:?}"
        );
        window.click("inspector-layout", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        assert!(
            inspector.origin.y >= sidebar.bottom() && inspector.right() <= sidebar.right() + px(1.),
            "the panel is under the sidebar now: {inspector:?} against {sidebar:?}"
        );
        let column = sidebar.size.height.as_f32() + inspector.size.height.as_f32();
        let share = sidebar.size.height.as_f32() / column;
        assert!(
            (share - 0.6).abs() < 0.02,
            "the sidebar keeps the larger share of the column: {share} of {column}"
        );
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(app.navigation.panel_layout, PanelLayout::Below);
            assert_eq!(
                app.navigation.persistent_state().panel_layout,
                PanelLayout::Below,
                "the file keeps the shape the window was left in"
            );
        });
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

#[gpui_kit::test]
fn the_files_panel_can_be_hidden_on_its_own_in_either_layout(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let width = window.find("inspector-panel").bounds().size.width;

        window.click("inspector-hide", cx);
        assert!(window.try_find("inspector-panel").is_none());
        assert!(window.find("navigation-panel").visible());
        window.click("toggle-panels", cx);
        window.render_frame(cx);
        assert_eq!(window.find("inspector-panel").bounds().size.width, width);

        window.click("inspector-layout", cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        window.click("inspector-hide", cx);
        assert!(window.try_find("inspector-panel").is_none());
        assert!(window.find("navigation-panel").bounds().bottom() > sidebar.bottom());

        let shortcut = if cfg!(target_os = "macos") {
            "cmd-/"
        } else {
            "ctrl-/"
        };
        window.press(shortcut, cx);
        window.render_frame(cx);
        assert_eq!(window.find("inspector-panel").bounds(), inspector);
    })
    .unwrap();
    close(&fixture, cx);
}

/// The panels are drawn at the sizes the workspace file keeps.
///
/// The Files and Changes panel is a column of its own or a share of the column
/// under the sidebar, and the sidebar is a column of its own either way. The
/// file keeps all three, so a window that is opened again draws the panels
/// where they were left rather than at the widths a fresh window starts with.
#[gpui_kit::test]
fn the_panels_are_drawn_at_the_sizes_the_file_keeps(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git_with};

    let fixture = open_git_with(cx, |navigation| {
        navigation.sidebar_width = 300.;
        navigation.panel_width = 360.;
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        assert!(
            (sidebar.size.width.as_f32() - 300.).abs() < 1.,
            "the sidebar is at the width the file kept: {sidebar:?}"
        );
        assert!(
            (inspector.size.width.as_f32() - 360.).abs() < 1.,
            "the panel is at the width the file kept: {inspector:?}"
        );
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// The column keeps the share the workspace file keeps.
///
#[gpui_kit::test]
fn stacked_panels_stay_in_bounds_at_both_split_limits(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::open_git_with;

    for share in [0.1, 0.9] {
        let fixture = open_git_with(cx, move |navigation| {
            navigation.panel_layout = PanelLayout::Below;
            navigation.column_sidebar_share = share;
        });
        for height in [1400., 600., 884., 2560., 600., 1440.] {
            cx.update_window(fixture.handle, |_, window, cx| {
                window.resize(size(px(1000.), px(height)));
                window.bounds_changed(cx);
            })
            .unwrap();
            cx.update_window(fixture.handle, |_, window, cx| {
                for _ in 0..3 {
                    window.render_frame(cx);
                    let top = window.find("navigation-panel").bounds();
                    let bottom = window.find("inspector-panel").bounds();
                    assert!(top.size.height >= px(120.) && bottom.size.height >= px(120.));
                    assert_eq!(top.bottom(), bottom.top());
                    assert_eq!(bottom.bottom(), window.viewport_size().height);
                }
            })
            .unwrap();
        }
        close(&fixture, cx);
    }
}

/// The one-column layout divides the column between the sidebar and the Files
/// panel, and the split is a share of the column's height, so the file keeps
/// the share rather than a height: the column divides the way it was drawn
/// whatever the window's height is.
#[gpui_kit::test]
fn the_column_keeps_the_share_the_file_keeps(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git_with};

    let fixture = open_git_with(cx, |navigation| {
        navigation.panel_layout = PanelLayout::Below;
        navigation.column_sidebar_share = 0.35;
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        let column = sidebar.size.height.as_f32() + inspector.size.height.as_f32();
        let share = sidebar.size.height.as_f32() / column;
        assert!(
            (share - 0.35).abs() < 0.02,
            "the column divides at the share the file kept: {share} of {column}"
        );
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// A size that arrives after the panels were drawn is taken.
///
/// The workspace file is read while the window is opening, so the sizes it
/// holds arrive after the panels have been drawn at the widths a fresh window
/// starts with. The panels are given those sizes again, or the window would
/// keep the width it was first drawn at and the file would be the only place
/// the size existed.
#[gpui_kit::test]
fn a_size_that_arrives_late_is_taken(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};

    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        assert!(
            (sidebar.size.width.as_f32() - 240.).abs() < 1.,
            "the width a fresh window starts with: {sidebar:?}"
        );
        // What the file holds arrives here, once the window has opened.
        fixture.view.update(cx, |app, cx| {
            app.navigation.sidebar_width = 320.;
            app.navigation.panel_width = 380.;
            app.reset_panel_sizes(cx);
            cx.notify();
        });
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        assert!(
            (sidebar.size.width.as_f32() - 320.).abs() < 1.,
            "the sidebar takes the size that arrived late: {sidebar:?}"
        );
        assert!(
            (inspector.size.width.as_f32() - 380.).abs() < 1.,
            "the panel takes the size that arrived late: {inspector:?}"
        );
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// The width the workspace file keeps, once it holds the one the window has.
///
/// The writer is a thread of its own, so the file is a moment behind the
/// window.
fn saved_width(path: &Path, wanted: f32) -> Option<f32> {
    saved_field(path, wanted, |state| state.sidebar_width)
}

/// The Files panel's own width, once the file holds the one the window has.
fn saved_panel_width(path: &Path, wanted: f32) -> Option<f32> {
    saved_field(path, wanted, |state| state.panel_width)
}

/// Wait for the file to hold a width, and answer it.
fn saved_field(
    path: &Path,
    wanted: f32,
    read: impl Fn(&muster_core::navigation::NavigationState) -> f32,
) -> Option<f32> {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if let Ok(state) = muster_core::navigation::load(path) {
            let width = read(&state);
            if (width - wanted).abs() < 1. {
                return Some(width);
            }
        }
        std::thread::sleep(POLL);
    }
    None
}

/// A divider that was dragged is kept.
///
/// The workspace file keeps the sidebar's width, the Files panel's own width
/// and the column's share, and a drag is what changes them.
#[gpui_kit::test]
fn a_dragged_divider_is_kept(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use crate::state_writer::StateWriter;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native-workspace.json");
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, _| {
        app.terminals_state
            .owner
            .install_writer(Some(StateWriter::new(path.clone()).unwrap()));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let edge = sidebar.right();
        let y = sidebar.center().y;
        window.drag(
            gpui_kit::point(edge, y),
            gpui_kit::point(edge + px(60.), y),
            cx,
        );
        window.render_frame(cx);
    })
    .expect("the window lays out");
    let width = fixture
        .view
        .read_with(cx, |app, _| app.navigation.sidebar_width);
    assert!(width > 250., "the sidebar's width was not kept: {width}");
    let saved = saved_width(&path, width).expect("the dragged width never reached the file");
    assert!((saved - width).abs() < 1., "{saved} against {width}");
    close(&fixture, cx);
}

/// The Files panel's own width is kept when its divider is dragged.
#[gpui_kit::test]
fn a_dragged_panel_divider_is_kept(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};

    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let inspector = window.find("inspector-panel").bounds();
        let edge = inspector.left();
        let y = inspector.center().y;
        window.drag(
            gpui_kit::point(edge, y),
            gpui_kit::point(edge - px(60.), y),
            cx,
        );
        window.render_frame(cx);
        let width = fixture
            .view
            .read_with(cx, |app, _| app.navigation.panel_width);
        assert!(width > 300., "the panel's width was not kept: {width}");
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// The column's share is kept when its divider is dragged.
#[gpui_kit::test]
fn a_dragged_column_divider_is_kept(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git_with};

    let fixture = open_git_with(cx, |navigation| {
        navigation.panel_layout = PanelLayout::Below;
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let edge = sidebar.bottom();
        let x = sidebar.center().x;
        window.drag(
            gpui_kit::point(x, edge),
            gpui_kit::point(x, edge + px(80.)),
            cx,
        );
        window.render_frame(cx);
        let share = fixture
            .view
            .read_with(cx, |app, _| app.navigation.column_sidebar_share);
        assert!(share > 0.65, "the column's share was not kept: {share}");
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// A window that was resized keeps the panels' widths.
///
/// A resizable group rescales its slots when the window is resized, so the
/// widths the window goes on to draw at are not the widths the file keeps
/// unless they are read back. The drag is answered by the group's own resize
/// callback; a window that was resized is answered by nothing.
#[gpui_kit::test]
fn a_resized_window_keeps_the_panels_widths(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};
    use crate::state_writer::StateWriter;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native-workspace.json");
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, _| {
        app.terminals_state
            .owner
            .install_writer(Some(StateWriter::new(path.clone()).unwrap()));
    });
    let drawn = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.resize(size(px(1280.), px(800.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let before = window.find("navigation-panel").bounds().size.width;
            // The window itself is resized: the group rescales its slots.
            window.resize(size(px(1600.), px(800.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let after = window.find("navigation-panel").bounds().size.width;
            assert!(
                after > before,
                "the sidebar grew with the window: {before:?} {after:?}"
            );
            after
        })
        .expect("the window lays out");
    // The reading is taken after the frame, because the group lays its slots
    // out after the frame is built.
    let width = fixture
        .view
        .read_with(cx, |app, _| app.navigation.sidebar_width);
    assert!(
        (width - drawn.as_f32()).abs() < 1.,
        "the width the window drew at was not kept: {width} against {drawn:?}"
    );
    let saved = saved_width(&path, width).expect("the resized width never reached the file");
    assert!((saved - width).abs() < 1., "{saved} against {width}");
    close(&fixture, cx);
}

/// A window that was resized keeps the panels' widths, at their limits too.
///
/// A group rescales its slots when the window is resized, and it rescales them
/// without regard for the panels' own limits: the size it holds can be one the
/// panel may not take. The panel is drawn at the limit, and the limit is what
/// the file keeps. A size the panel may not take is not a size it was drawn
/// at, and keeping the old one loses the width the window is drawn at.
#[gpui_kit::test]
fn a_resized_window_keeps_the_panels_widths_at_their_limits(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git_with};
    use crate::state_writer::StateWriter;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native-workspace.json");
    let fixture = open_git_with(cx, |navigation| {
        navigation.sidebar_width = 300.;
        navigation.panel_width = 360.;
    });
    fixture.view.update(cx, |app, _| {
        app.terminals_state
            .owner
            .install_writer(Some(StateWriter::new(path.clone()).unwrap()));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        // The window is resized: the group rescales its slots, and the panel's
        // share of the wider window is past the width the panel may take.
        window.resize(size(px(1800.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let inspector = window.find("inspector-panel").bounds();
        assert!(
            (inspector.size.width.as_f32() - 480.).abs() < 1.,
            "the panel is drawn at the width it may take: {inspector:?}"
        );
    })
    .expect("the window lays out");
    let width = fixture
        .view
        .read_with(cx, |app, _| app.navigation.panel_width);
    assert!(
        (width - 480.).abs() < 1.,
        "the width the window drew at was not kept: {width}"
    );
    let saved = saved_panel_width(&path, width).expect("the resized width never reached the file");
    assert!((saved - width).abs() < 1., "{saved} against {width}");
    close(&fixture, cx);
}

/// The empty state belongs to the middle of the panel it is drawn in.
///
/// A checkout with no terminal open leaves the middle panel holding one
/// sentence and the action that fills it, and that pair belongs in the middle
/// of a panel rather than pinned under the title bar of a window 800px tall.
/// The state says so with `justify_center`, which centres nothing unless it is
/// as tall as the panel it centres itself in -- and `flex_1` was asking for that
/// height from a parent that lays its children out as blocks, where a flex
/// property grows nothing. Both rectangles are read off the drawn window: the
/// state, and the panel it has to cover, whose edges are the sidebar's and the
/// inspector's.
#[gpui_kit::test]
fn the_empty_state_sits_in_the_middle_of_the_main_panel(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{close, open_git};

    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        let empty = window.find("empty-state").bounds();
        let action = window.find("empty-action").bounds();
        let panel = gpui_kit::point(
            px((sidebar.right().as_f32() + inspector.origin.x.as_f32()) / 2.),
            sidebar.center().y,
        );
        assert!(
            (empty.center().x - panel.x).abs() <= px(1.)
                && (empty.center().y - panel.y).abs() <= px(1.),
            "the empty state covers the panel between the sidebar and the \
             inspector, so its middle is the panel's: {empty:?} is centred at \
             {:?}, not {:?}",
            empty.center(),
            panel,
        );
        assert!(
            (action.center().x - panel.x).abs() <= px(1.),
            "and the action in it is centred on the panel's middle rather than \
             beside its left edge: {action:?} against {:?}",
            panel,
        );
    })
    .expect("the window lays out");
    close(&fixture, cx);
}

/// The grid is the middle panel, so it is what the middle panel is given.
///
/// A window that only grows is not a window the parser was told about: the PTY
/// keeps the columns and rows it was last asked for, and the grid is drawn at
/// that size into a body of another one.
#[gpui_kit::test]
fn resizing_the_window_resizes_the_terminal_grid(cx: &mut TestAppContext) {
    let backend = Arc::new(TerminalBackend::default());
    let session = session(&backend, "cat");
    let (handle, window) = open(cx, size(px(1200.), px(800.)), &backend, &session);
    settle(cx, handle);
    let before = window.read_with(cx, |app, cx| {
        app.terminal()
            .expect("a spawned shell has a grid")
            .read(cx)
            .applied_size()
    });

    cx.update_window(handle, |_, window, cx| {
        window.resize(size(px(1600.), px(1000.)));
        window.bounds_changed(cx);
    })
    .expect("the window takes its new size");
    settle(cx, handle);
    let after = window.read_with(cx, |app, cx| {
        app.terminal()
            .expect("a spawned shell has a grid")
            .read(cx)
            .applied_size()
    });

    assert!(
        after.0 > before.0 && after.1 > before.1,
        "a window that grew from {before:?} to 1600x1000 left the grid at {after:?}"
    );
    cx.update_window(handle, |_, window, _| window.remove_window())
        .expect("the window closes");
    cx.run_until_parked();
    let _ = session.close().wait();
}

/// The last line the shell writes is a line somebody can see.
///
/// The grid is one row per whole cell of the box it is given, and the child is
/// told about exactly those rows. A grid that reaches past the bottom of the
/// window does not have its last row clipped on screen -- the window cuts it
/// off, and the line the shell just wrote is a line nobody can read and no
/// scroll brings back. The title bar is what makes the difference: it is the
/// one part of this window the grid does not start at the top of.
#[gpui_kit::test]
fn the_grid_ends_inside_the_window(cx: &mut TestAppContext) {
    use crate::app::sidebar_tests::{dispose, open};

    let fixture = open(cx);
    // A window with room for the panels' own height, and one with less than
    // they ask for: the second is where a grid that measures what it was
    // given ends up with a row the window cannot show.
    for wanted in [size(px(1280.), px(800.)), size(px(1280.), px(190.))] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.resize(wanted);
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
        })
        .expect("the window takes its new size");
        cx.run_until_parked();

        let bottom = fixture.view.read_with(cx, |app, cx| {
            app.terminal()
                .expect("the fixture opens a shell")
                .read(cx)
                .drawn_bottom()
                .expect("the grid measured a cell")
        });
        let viewport = cx
            .update_window(fixture.handle, |_, window, _| window.viewport_size())
            .expect("the window has a viewport");
        assert!(
            bottom <= viewport.height,
            "at {wanted:?} the grid's last row ends at {bottom:?}, below a window that ends at \
             {:?}: the shell writes a line this window cannot show",
            viewport.height
        );
    }

    dispose(&fixture, cx);
}
