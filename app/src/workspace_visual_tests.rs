//! Offscreen Metal capture of the real workspace, not the desktop or a mock UI.
use super::*;
use crate::material::Material;
use gpui_kit::{base::Root, rgb, HeadlessAppContext};
use muster_core::files::{FileEntry, FilePreview};
use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};

fn workspace(material: Material, narrow: bool, cx: &mut Context<TerminalWindow>) -> TerminalWindow {
    // No startup, login shell, services, state writer or Git discovery.
    let mut app = TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
    crate::theme::apply_overlay_material(material, cx);
    app.frame.system_material = material;
    app.frame.material = material;
    let id = String::from("checkout");
    let root = String::from("/fixtures/studio/atlas");
    let repo = Repo {
        id: "atlas".into(),
        kind: RepoKind::Git,
        name: "Atlas".into(),
        root: root.clone(),
        default_branch: Some("main".into()),
        branches: vec!["main".into()],
        created_at: "fixture".into(),
        last_opened_at: "fixture".into(),
        checkouts: vec![Checkout {
            id: id.clone(),
            repo_id: "atlas".into(),
            path: root.clone(),
            canonical_path: root,
            is_primary: true,
            branch: Some("main".into()),
            head: Some("abc1234".into()),
            ahead_of_default: Some(0),
            changed_files: 2,
            is_missing: false,
            sessions: Vec::new(),
        }],
    };
    app.navigation.merge(
        navigation::OpenedDirectory {
            repo,
            checkout_id: id.clone(),
        },
        true,
    );
    if narrow {
        app.navigation.panel_width = 200.;
        app.navigation.column_sidebar_share = 0.9;
    }
    let file = "src/navigation.rs";
    app.files_panel
        .selected_file
        .insert(id.clone(), file.into());
    app.navigation.pin_view(ViewPin {
        checkout_id: id.clone(),
        kind: ViewKind::Preview,
        path: Some(file.into()),
    });
    for (folder, names) in [
        ("", &["src", "Cargo.toml", "README.md"][..]),
        (
            "src",
            &["lib.rs", "navigation.rs", "workspace_configuration.rs"][..],
        ),
    ] {
        let key = (id.clone(), folder.to_owned());
        if !folder.is_empty() {
            app.files_panel.expanded_files.insert(key.clone());
        }
        app.files_panel.file_entries.insert(
            key,
            names
                .iter()
                .map(|&name| FileEntry {
                    name: name.into(),
                    path: if folder.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{folder}/{name}")
                    },
                    directory: name == "src",
                })
                .collect(),
        );
    }
    // Coalesce the document's refresh request into a synthetic pending read.
    app.files_panel.git_status_running.insert(id.clone());
    let mut status = status_of(&[
        (file, "M"),
        ("README.md", "A"),
        ("core/src/main.rs", "M"),
        ("app/src/main.rs", "A"),
        ("assets/colors.json", "R"),
    ]);
    status.files[0].additions = Some(36);
    status.files[0].deletions = Some(8);
    status.files[1].additions = Some(6);
    status.files[2].additions = Some(24);
    status.files[2].deletions = Some(9);
    status.files[3].additions = Some(1024);
    status.files[4].old_path = Some("assets/palette.json".into());
    app.files_panel
        .status_index
        .insert(id.clone(), crate::inspector::status_index(&status));
    app.files_panel.git_status.insert(id.clone(), status);
    app.review.notes.insert(
        id.clone(),
        vec![ReviewNote {
            id: "range".into(),
            checkout_id: id.clone(),
            path: file.into(),
            side: ReviewSide::New,
            line_start: 2,
            line_end: Some(3),
            content: "Keep the selected item in view".into(),
            code: "offset".into(),
            code_hash: review_anchor_hash("offset"),
            outdated: false,
        }],
    );
    app.document_pane.open_document = Some((id, DocumentPreview::Text(FilePreview {
        path: file.into(),
        text: "// First visible item\nfn offset(row: usize) -> usize {\n    row.saturating_sub(1)\n}\n".into(),
    })));
    app
}

fn show_patch(app: &mut TerminalWindow) {
    let id = "checkout".to_string();
    let path = "src/navigation.rs".to_string();
    let patch = "diff --git a/src/navigation.rs b/src/navigation.rs\n--- a/src/navigation.rs\n+++ b/src/navigation.rs\n@@ -1,3 +1,3 @@\n fn offset(row: usize) -> usize {\n-    row - 1\n+    row.saturating_sub(1)\n }\n";
    app.document_pane.open_document = None;
    app.navigation.views.clear();
    app.files_panel.git_diff.insert(
        (id.clone(), path.clone()),
        navigation::FileDiff {
            path: path.clone(),
            patch: patch.into(),
            syntax_sources: None,
            revision: "sample".into(),
            hunks: Vec::new(),
            total_lines: 8,
            is_binary: false,
            image: None,
            large: false,
            too_large: false,
            symlink_target: None,
        },
    );
    app.diff_pane.open_diff = Some((id, Some(path)));
}

/// A short-lived PTY running only cat, never the user's shell or startup files.
fn show_terminal(
    app: &mut TerminalWindow,
    path: &std::path::Path,
    cx: &mut Context<TerminalWindow>,
) -> TerminalSession {
    let id = "fixture-terminal".to_string();
    let mut config =
        TerminalSessionConfig::new(id.clone(), path.into(), 80, 24, Some("/bin/cat".into()));
    config.args = Some(Vec::new());
    let session =
        TerminalSession::spawn(app.terminals_state.owner.backend().clone(), config).unwrap();
    session.start_at(80, 24).unwrap();
    session.send_text("Atlas / build complete").unwrap();
    let shell = Arc::new(OwnedShell {
        session: session.clone(),
        metrics: Arc::new(Mutex::new(UNMEASURED_CELL)),
    });
    let view = cx.new(|cx| TerminalView::in_workspace(session.clone(), shell.metrics.clone(), cx));
    app.terminals_state.terminals.insert(
        id.clone(),
        LiveTerminal {
            checkout_id: "checkout".into(),
            view,
            shell,
        },
    );
    app.diff_pane.open_diff = None;
    assert!(app.navigation.add_session(
        Session {
            id,
            name: "Build".into(),
            checkout_id: "checkout".into(),
            created_at: "fixture".into(),
            session_type: SessionType::Shell,
            status: SavedSessionStatus::Active,
        },
        Some(app.navigation.revision),
    ));
    session
}

/// Exercise a populated sidebar with real foreground detection. As in
/// the Pi status tests, the foreground child is a fixture, not a live agent.
fn sidebar_fixture(
    app: &mut TerminalWindow,
    root: &std::path::Path,
    cx: &mut Context<TerminalWindow>,
) -> Vec<TerminalSession> {
    let repo = &mut app.navigation.repos[0];
    let mut branch = repo.checkouts[0].clone();
    branch.sessions.clear();
    branch.is_primary = false;
    for (id, name) in [("filter", "feat/quick-find"), ("fix", "fix/scroll")] {
        branch.id = id.into();
        branch.path = format!("/fixtures/{name}");
        branch.canonical_path = branch.path.clone();
        branch.branch = Some(name.into());
        repo.checkouts.push(branch.clone());
    }
    let mut template = repo.clone();
    template.checkouts.truncate(1);
    template.checkouts[0].sessions.clear();
    for name in ["API", "Atlas Docs"] {
        let mut other = template.clone();
        other.name = name.into();
        other.id = name.into();
        other.root = format!("/fixtures/{name}");
        other.checkouts[0].id = format!("{name}-primary");
        other.checkouts[0].repo_id = name.into();
        other.checkouts[0].path = other.root.clone();
        other.checkouts[0].canonical_path = other.root.clone();
        app.navigation.folded_repos.insert(other.id.clone());
        app.navigation.repos.push(other);
    }
    app.files_panel.diff_totals.insert(
        "filter".into(),
        DiffTotals {
            additions: 46,
            deletions: 9,
        },
    );
    app.files_panel.diff_totals.insert(
        "fix".into(),
        DiffTotals {
            additions: 7,
            deletions: 2,
        },
    );
    app.clear_document(cx);
    app.navigation.panel_layout = PanelLayout::Side;
    app.reset_panel_sizes(cx);
    app.navigation.folded_checkouts.insert("checkout".into());
    std::os::unix::fs::symlink("/bin/sh", root.join("pi")).unwrap();
    let mut sessions = Vec::new();
    for (id, checkout, name, state) in [
        ("build", "filter", "Build", "working"),
        ("runner", "filter", "Test suite", ""),
        ("check", "fix", "Check", "blocked"),
        ("verify", "fix", "Test suite", ""),
    ] {
        let mut config =
            TerminalSessionConfig::new(id.to_string(), root.into(), 80, 24, Some("/bin/sh".into()));
        config.status_interval = Duration::from_millis(20);
        config.args = Some(Vec::new());
        config.env.push(("ENV".into(), "/dev/null".into()));
        config.env.push(("HOME".into(), root.as_os_str().into()));
        let session =
            TerminalSession::spawn(app.terminals_state.owner.backend().clone(), config).unwrap();
        session.start_at(80, 24).unwrap();
        if !state.is_empty() {
            let script = format!(
                "./pi -c 'while :; do printf \"\\033]7501;state={state}\\007\"; sleep 0.1; done'\n"
            );
            session.send_text(&script).unwrap();
        }
        let shell = Arc::new(OwnedShell {
            session: session.clone(),
            metrics: Arc::new(Mutex::new(UNMEASURED_CELL)),
        });
        let view =
            cx.new(|cx| TerminalView::in_workspace(session.clone(), shell.metrics.clone(), cx));
        app.terminals_state.terminals.insert(
            id.into(),
            LiveTerminal {
                checkout_id: checkout.into(),
                view,
                shell,
            },
        );
        assert!(app.navigation.add_session(
            Session {
                id: id.into(),
                name: name.into(),
                checkout_id: checkout.into(),
                created_at: "fixture".into(),
                session_type: SessionType::Shell,
                status: SavedSessionStatus::Active,
            },
            None
        ));
        sessions.push(session);
    }
    assert!(app.navigation.select_session("build"));
    app.files_panel
        .file_entries
        .insert(("filter".into(), String::new()), Vec::new());
    // The active worktree has a completed status, not a pending refresh.
    app.files_panel.git_status.insert(
        "filter".into(),
        status_of(&[
            ("src/filter.rs", "M"),
            ("src/lib.rs", "M"),
            ("README.md", "A"),
        ]),
    );
    cx.notify();
    sessions
}

/// Time the request-to-layout path separately from PNG I/O and GPU
/// readback. This is not an estimate of display refresh rate.
fn measure_focus_toggle(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    prefix: &str,
) {
    fn distribution(label: &str, samples: &mut [Duration]) {
        samples.sort_unstable();
        let n = samples.len();
        let percentile = |pct: usize| samples[(pct * n).div_ceil(100) - 1];
        eprintln!(
            "{label} ({n}) p50={:?} p95={:?} max={:?}",
            percentile(50),
            percentile(95),
            samples[n - 1]
        );
    }

    let mut hide = [Duration::ZERO; 20];
    let mut show = [Duration::ZERO; 20];
    for i in 0..40 {
        cx.run_until_parked();
        let showing = i % 2 != 0;
        let elapsed = cx
            .update_window(handle, |_, window, cx| {
                let started = std::time::Instant::now();
                window.click("toggle-panels", cx);
                window.render_frame(cx);
                let elapsed = started.elapsed();
                assert_eq!(window.try_find("navigation-panel").is_some(), showing);
                elapsed
            })
            .unwrap();
        let samples = if showing { &mut show } else { &mut hide };
        samples[i / 2] = elapsed;
    }
    distribution(
        &format!("{prefix}: toggle + layout"),
        &mut [hide, show].concat(),
    );
    distribution(&format!("{prefix}: hide"), &mut hide);
    distribution(&format!("{prefix}: restore"), &mut show);
}

fn capture_frame(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    directory: &std::path::Path,
    prefix: &str,
    state: &str,
) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.capture_screenshot(handle)
        .unwrap()
        .save(directory.join(format!("{prefix}-{state}.png")))
        .unwrap();
}

fn start_gallery(cx: &mut HeadlessAppContext, directory: &std::path::Path) {
    let mut view = None;
    let handle: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(900.), px(600.)), |window, cx| {
            let app = cx.new(|cx| {
                let mut app = TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
                crate::theme::apply_overlay_material(Material::Glass, cx);
                app.frame.material = Material::Glass;
                app
            });
            view = Some(app.clone());
            cx.new(|cx| Root::new(app, window, cx).bg(rgb(0x216bff)))
        })
        .unwrap()
        .into();
    let view = view.unwrap();
    capture_frame(cx, handle, directory, "start", "empty");
    cx.update_window(handle, |_, window, cx| {
        let empty = window.find("empty-state").bounds();
        let sidebar = window.find("navigation-panel").bounds();
        assert_eq!(empty.left(), sidebar.right());
        assert_eq!(empty.right(), window.viewport_size().width);
        assert!(window.try_find("inspector-panel").is_none());
        assert_eq!(window.find("empty-action").label(), Some("Open directory"));
        let shortcut = window.find("empty-shortcut").bounds();
        let action = window.find("empty-action").bounds();
        assert!(shortcut.top() >= action.bottom());
        assert!(action.top() >= window.find("empty-heading").bounds().bottom());
        assert!((empty.center().x - action.center().x).abs() <= px(1.));
        assert!(window.find("sidebar-empty").bounds().size.width <= sidebar.size.width);
        view.update(cx, |app, cx| {
            app.interaction.opening = true;
            cx.notify();
        });
    })
    .unwrap();
    capture_frame(cx, handle, directory, "start", "opening");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find("empty-action").disabled(), Some(true));
        view.update(cx, |app, cx| {
            app.interaction.opening = false;
            app.open_directory_fallback(window, cx);
        });
    })
    .unwrap();
    capture_frame(cx, handle, directory, "start", "path");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| app.submit_open_directory(window, cx));
    })
    .unwrap();
    capture_frame(cx, handle, directory, "start", "path-error");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("open-directory-error").visible());
        assert!(view
            .read(cx)
            .dialogs
            .open_directory
            .as_ref()
            .unwrap()
            .error
            .is_some());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(view.read(cx).dialogs.open_directory.is_none());
        window.remove_window();
    })
    .unwrap();
    view.update(cx, |app, _| app.terminals_state.owner.stop());
}

/// In focus mode the picker owns typed text, even over a live foreground
/// task. The two Test suite rows belong to different worktrees.
fn session_gallery(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    output: &std::path::Path,
) {
    use gpui_kit::component::IndexPath;
    let prefix = "sessions";
    cx.update_window(handle, |_, window, cx| {
        window.click("toggle-panels", cx);
        window.render_frame(cx);
        assert!(window.find("titlebar-panels-hint").visible());
        view.update(cx, |app, cx| {
            assert!(
                crate::command_palette::PaletteAction::SwitchSession.run_shortcut(app, window, cx)
            );
        });
    })
    .unwrap();
    for (state, query, expected) in [
        (
            "all",
            "",
            &["fixture-terminal", "build", "runner", "check", "verify"][..],
        ),
        ("branch", "scroll", &["check", "verify"][..]),
        ("next", "", &["check", "verify"][..]),
        ("empty", " no-match", &[][..]),
    ] {
        let next = state == "next";
        if next {
            cx.update_window(handle, |_, window, cx| window.press("down", cx))
                .unwrap();
        } else if !query.is_empty() {
            cx.update_window(handle, |_, window, cx| window.input(query, cx))
                .unwrap();
        }
        capture_frame(cx, handle, output, prefix, state);
        let screenshot = cx.capture_screenshot(handle).unwrap();
        cx.update_window(handle, |_, window, cx| {
            let fill = crate::theme::Roles::of(cx).selected.to_rgb();
            let scale = window.scale_factor();
            assert!(window.find("session-search-footer").visible());
            assert_eq!(
                window.try_find("session-search-empty").is_some(),
                expected.is_empty()
            );
            for (index, id) in expected.iter().enumerate() {
                let row = window.find(format!("session-choice-{id}"));
                assert!(row.visible());
                assert_eq!(row.bounds().size.height, px(26.));
                let selected = index == usize::from(next);
                assert_eq!(
                    window.find(IndexPath::new(index)).selected(),
                    Some(selected)
                );
                // Check the actual highlight as well as the command model:
                // the custom content is painted by a virtualized canvas.
                let bounds = row.bounds();
                let x = ((bounds.left().as_f32() + 5.) * scale) as u32;
                let y = (bounds.center().y.as_f32() * scale) as u32;
                let [r, g, b, _] = screenshot.get_pixel(x, y).0;
                let highlighted = [r, g, b]
                    .into_iter()
                    .zip([fill.r, fill.g, fill.b])
                    .all(|(value, expected)| (f32::from(value) - expected * 255.).abs() < 2.);
                assert_eq!(highlighted, selected, "{state}: {id}");
            }
            assert_eq!(
                view.read(cx).navigation.active_session.as_deref(),
                Some("build")
            );
        })
        .unwrap();
    }
    cx.update_window(handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(view
            .read(cx)
            .terminal()
            .unwrap()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window));
        assert!(window.try_find("navigation-panel").is_none());
    })
    .unwrap();
}

/// Exercise gallery states separately from color sampling: a dialog can
/// legitimately cover every sample point. No native prompts or mutations.
fn gallery(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    directory: &std::path::Path,
    prefix: &str,
) {
    measure_focus_toggle(cx, handle, prefix);
    let capture = |cx: &mut HeadlessAppContext, state: &str| {
        capture_frame(cx, handle, directory, prefix, state)
    };
    cx.update_window(handle, |_, window, cx| {
        window.click("toggle-panels", cx);
    })
    .unwrap();
    capture(cx, "focus");
    cx.update_window(handle, |_, window, cx| {
        let toggle = window.find("toggle-panels").bounds();
        let repo = window.find("repo-crumb").bounds();
        assert!(repo.left() >= toggle.right() && repo.left() - toggle.right() <= px(12.));
        assert!(window.try_find("navigation-panel").is_none());
        assert!(window.try_find("inspector-panel").is_none());
        window.click("toggle-panels", cx);
        window.render_frame(cx);
        window.click("titlebar-commands", cx);
    })
    .unwrap();
    capture(cx, "commands");
    cx.update_window(handle, |_, window, cx| {
        let row = window.find("command-result-0").bounds();
        let last = window.find("command-result-8").bounds();
        assert_eq!(row.size.height, px(crate::theme::compact::ROW_HEIGHT));
        let last_action = window.find("command-result-9").bounds();
        assert_eq!(last_action.size.height, row.size.height);
        assert!(last.bottom() <= last_action.top());
        assert!(last_action.bottom() <= window.find("commands-footer").bounds().top());
        window.press("down", cx);
    })
    .unwrap();
    // Capture the new highlight after the keyboard event has been dispatched.
    capture(cx, "commands-next");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find("command-result-1").selected(), Some(true));
        window.input("worktree", cx);
    })
    .unwrap();
    capture(cx, "commands-filtered");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find("command-result-8").selected(), Some(true));
        assert!(window.try_find("command-result-0").is_none());
        window.input("zzz", cx);
    })
    .unwrap();
    capture(cx, "commands-empty");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("commands-empty").visible());
        window.press("escape", cx);
        view.update(cx, |app, cx| {
            assert!(app.dialogs.command_palette.is_none());
            assert!(
                crate::command_palette::PaletteAction::SwitchSession.run_shortcut(app, window, cx)
            );
        });
    })
    .unwrap();
    capture(cx, "switch");
    cx.update_window(handle, |_, window, cx| {
        window.press("escape", cx);
        view.update(cx, |app, cx| {
            assert!(app.dialogs.command_palette.is_none());
            let mut field = |text: &'static str| {
                cx.new(|cx| {
                    let mut input = InputState::new(window, cx);
                    input.set_value(text, window, cx);
                    input
                })
            };
            app.dialogs.worktree = Some(WorktreeDraft {
                request_id: 1,
                repo_id: "atlas".into(),
                task: field("filter-results"),
                branch: field("feat/filter-results"),
                base: field("main"),
                location: Some("/fixtures/studio/atlas/.worktrees".into()),
                branch_edited: false,
                syncing_branch: false,
                loading_defaults: false,
                busy: false,
                error: None,
                _subscriptions: vec![],
            });
            cx.notify();
        });
    })
    .unwrap();
    capture(cx, "worktree");
    view.update(cx, |app, cx| {
        app.dialogs.worktree.as_mut().unwrap().error =
            Some("The branch feat/filter-results already exists. Choose another name.".into());
        cx.notify();
    });
    capture(cx, "worktree-error");
    cx.update_window(handle, |_, window, cx| {
        let error = window.find("worktree-error").bounds();
        assert!(error.bottom() <= window.find("worktree-create").bounds().top());
        let submit = window.find("worktree-create").bounds();
        assert!(submit.bottom() <= window.viewport_size().height);
        window.click("worktree-cancel", cx);
    })
    .unwrap();
    // The fixture offers real controls but exercises Cancel only. No
    // worker gets permission to touch a checkout or remove a branch.
    view.update(cx, |app, cx| {
        let repo = &mut app.navigation.repos[0];
        let mut other = repo.checkouts[0].clone();
        other.id = "cleanup".into();
        other.is_primary = false;
        other.sessions.clear();
        other.branch = Some("feat/filter-results".into());
        other.path = "/fixtures/studio/atlas/.worktrees/filter-results".into();
        other.canonical_path = other.path.clone();
        app.dialogs.worktree_removal = Some(WorktreeRemovalDraft {
            request_id: 2,
            repo_id: repo.id.clone(),
            checkout_id: other.id.clone(),
            info: Some(navigation::WorktreeRemovalInfo {
                checkout_id: other.id.clone(),
                path: other.path.clone(),
                branch: other.branch.clone(),
                head: Some("abc1234".into()),
                dirty_files: vec!["src/filter.rs".into(), "tests/search.rs".into()],
                submodules: Vec::new(),
                default_branch: Some("main".into()),
                default_ref: Some("refs/heads/main".into()),
                unmerged_commits: 2,
            }),
            loading: false,
            busy: false,
            dirty_confirmed: false,
            unmerged_confirmed: false,
            delete_branch: false,
            error: None,
        });
        repo.checkouts.push(other);
        cx.notify();
    });
    capture(cx, "remove");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find("worktree-delete").disabled(), Some(true));
        assert!(window.find("worktree-archive").bounds().bottom() <= window.viewport_size().height);
        window.click("worktree-removal-cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).dialogs.worktree_removal.is_none());
        window.right_click("select-session-fixture-terminal", cx);
    })
    .unwrap();
    capture(cx, "terminal-menu");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.within("items").find(0usize).visible());
        window.press("escape", cx);
        window.render_frame(cx);
        view.update(cx, |app, cx| {
            app.start_rename("fixture-terminal", window, cx)
        });
    })
    .unwrap();
    capture(cx, "terminal-rename");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("rename-session-fixture-terminal").visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(view.read(cx).interaction.editing.is_none());
        window.click("actions-atlas", cx);
    })
    .unwrap();
    capture(cx, "repo-menu");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.within("items").find(0usize).visible());
        window.press("escape", cx);
        window.render_frame(cx);
        crate::confirmation::ask(
            window,
            cx,
            "Remove Atlas from the panel?",
            "The folder stays on disk. Open terminals in Atlas will close.",
            &[
                (
                    "Cancel",
                    gpui_kit::component::button::ButtonVariant::Default,
                ),
                (
                    "Remove from panel",
                    gpui_kit::component::button::ButtonVariant::Danger,
                ),
            ],
            |answer, _, _| assert_eq!(answer, 0),
        );
    })
    .unwrap();
    capture(cx, "confirmation");
    cx.update_window(handle, |_, window, cx| {
        window.click(("confirmation-choice", 0usize), cx);
        window.render_frame(cx);
        view.update(cx, |app, cx| {
            app.navigation.repos[0].checkouts.retain(|item| item.id != "cleanup");
            app.push_info("Path copied to clipboard", cx);
            app.push_error("Could not save src/navigation.rs. The file changed on disk. Reload it or save your edits elsewhere.", cx);
        });
    }).unwrap();
    capture(cx, "notices");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("toast-stack").bounds().bottom() <= window.viewport_size().height);
        for _ in 0..2 {
            let id = view.read(cx).interaction.toasts.newest_id().unwrap();
            window.click(format!("dismiss-toast-{id}"), cx);
            window.render_frame(cx);
        }
        assert!(window.try_find("toast-stack").is_none());
    })
    .unwrap();
    for (state, path, text) in [
        ("markdown", "README.md", "# Atlas\n\nA workspace for Git and terminals.\n\n## Open a workspace\n\nChoose **Open directory**, then start a terminal.\n\n```sh\ncargo test --workspace\n```\n\n## Keyboard shortcuts\n\n- Toggle panels\n- Open commands\n"),
        ("table", "benchmarks.csv", "Case,Files,Matches,Mean (ms),P95 (ms)\nExact match,1000,8,0.23,0.35\nPrefix,1000,120,0.41,0.52\nUTF-8,1000,18,0.33,0.54\nNested folders,10000,74,1.62,2.95\n"),
    ] {
        view.update(cx, |app, cx| {
            assert!(app.dialogs.worktree.is_none());
            app.clear_document(cx);
            app.document_pane.document_target = Some(("checkout".into(), path.into()));
            app.files_panel.selected_file.insert("checkout".into(), path.into());
            app.document_pane.open_document = Some(("checkout".into(), DocumentPreview::Text(FilePreview {
                path: path.into(), text: text.into(),
            })));
            app.navigation.pin_view(ViewPin {checkout_id: "checkout".into(), kind: ViewKind::Preview, path: Some(path.into())});
            cx.notify();
        });
        capture(cx, state);
        cx.update_window(handle, |_, window, _| {
            assert!(window.find("document-reading-mode").visible());
            assert!(window.find("document-toggle-reading").visible());
            if state == "table" {
                assert!(window.find("document-table-grid-row-3").visible());
            } else {
                assert!(window.find("document-markdown").visible());
            }
        }).unwrap();
    }
}

/// Use real header controls and editor input, never writing the fixture
/// path. The checkerboard and the colored center exercise separate paint
/// paths. The source of an SVG must remain editable; a PNG has no source.
fn document_gallery(cx: &mut HeadlessAppContext, directory: &std::path::Path) {
    use crate::document::raster_image_from_bytes;
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="260" height="164">
        <rect x="8" y="10" width="244" height="144" rx="16" fill="#192436"/>
        <path d="M34 120L92 53L135 97L174 61L226 120Z" fill="#49c598"/>
        <circle cx="175" cy="40" r="13" fill="#ffce65"/>
        </svg>"##;
    let picture = image::RgbaImage::from_fn(184, 112, |x, y| {
        let inside = (x as i32 - 92).pow(2) + (y as i32 - 56).pow(2) < 42 * 42;
        image::Rgba(if inside {
            [239, 85, 62, 255]
        } else {
            [0, 0, 0, 0]
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let png = raster_image_from_bytes("assets/transparent.png", bytes.into_inner()).unwrap();

    for width in [900, 1440] {
        let mut view = None;
        let prefix = format!("document-{width}");
        let handle = cx
            .open_window(
                size(px(width as f32), px(if width == 900 { 600. } else { 884. })),
                |window, cx| {
                    let app = cx.new(|cx| workspace(Material::Graphite, width == 900, cx));
                    view = Some(app.clone());
                    cx.new(|cx| Root::new(app, window, cx))
                },
            )
            .unwrap()
            .into();
        let view = view.unwrap();
        cx.update_window(handle, |_, window, _| window.activate_window())
            .unwrap();
        for (state, path, source) in [
            ("markdown", "guides/accessibility/internationalization/keyboard-navigation-checklist.md", "# Keyboard navigation\n\nStart from **Commands**, then choose a worktree. Use the arrow keys to select a session.\n\n## Check the active view\n\n- Switch between a document and a terminal.\n- Close the menu without sending text.\n\n```rust\nlet row = selected.saturating_sub(1);\n```\n"),
            ("tsv", "reports/measurements.tsv", "ID\tRegion\tRows\tMean\tResult\n001\tCórdoba\t2\t1.48\tok\n003\tOsaka\t15200\t17.09\tok\n014\tParis\t98\t0.20\t—\n"),
            ("svg", "assets/landscape.svg", svg),
            ("png", "assets/transparent.png", ""),
        ] {
            view.update(cx, |app, cx| {
                // Match request_document_now: release the prior editor before installing an image.
                app.clear_document(cx);
                app.document_pane.document_target = Some(("checkout".into(), path.into()));
                app.files_panel.selected_file.insert("checkout".into(), path.into());
                let preview = if state == "png" {
                    DocumentPreview::Image { path: path.into(), image: png.clone() }
                } else {
                    DocumentPreview::Text(FilePreview {path: path.into(), text: source.into()})
                };
                app.document_pane.open_document = Some(("checkout".into(), preview));
                app.navigation.pin_view(ViewPin { checkout_id: "checkout".into(), kind: ViewKind::Preview, path: Some(path.into()) });
                cx.notify();
            });
            capture_frame(cx, handle, directory, &prefix, state);
            cx.update_window(handle, |_, window, cx| {
                let header = window.find("document-header").bounds();
                let close = window.find("close-document").bounds();
                assert!(close.right() <= header.right() && close.bottom() <= header.bottom());
                assert!(window.find("document-path").bounds().size.width > px(0.));
                if state == "markdown" {
                    assert_eq!(window.find("document-path").label(), Some(path));
                    assert!(window.find("document-basename").bounds().size.width > px(100.));
                }
                if state == "png" {
                    assert!(window.find("document-picture").visible());
                    assert!(window.try_find("document-reading-switch").is_none());
                    return;
                }
                let active = window.find("document-reading-mode");
                assert_eq!(active.selected(), Some(true));
                let preview = active.bounds();
                let target = window.find("document-toggle-reading").bounds();
                assert!(preview.right() <= target.left());
                assert!(target.right() <= header.right());
                window.click("document-toggle-reading", cx);
                window.render_frame(cx);
                window.render_frame(cx);
                assert_eq!(window.find("document-reading-mode").label(), Some("Source"));
                assert!(window.find("document-toggle-reading").bounds().right() <= window.find("document-reading-mode").bounds().left());
                let doc = view.read(cx).document_pane.document_view.as_ref().unwrap();
                assert!(doc.state.read(cx).focus_handle(cx).is_focused(window));
                assert_eq!(doc.state.read(cx).text().to_string(), source);
            }).unwrap();
            if state == "png" { continue; }
            if state == "markdown" {
                cx.update_window(handle, |_, window, cx| window.input("New draft ", cx)).unwrap();
                capture_frame(cx, handle, directory, &prefix, "dirty");
                cx.update_window(handle, |_, window, cx| {
                    assert!(window.find("document-unsaved").visible());
                    let header = window.find("document-header").bounds();
                    let close = window.find("close-document").bounds();
                    assert!(close.bottom() <= header.bottom() && close.right() <= header.right());
                    assert!(window.find("document-basename").bounds().size.width > px(64.));
                    assert!(window.find("save-document").visible());
                    assert_eq!(window.find("document-toggle-reading").disabled(), Some(true));
                    window.click("close-document", cx);
                }).unwrap();
                capture_frame(cx,handle,directory,&prefix,"save-prompt");
                cx.update_window(handle, |_,window,cx| {
                    window.press("escape",cx);
                    window.render_frame(cx);
                    assert!(view.read(cx).document_pane.document_view.as_ref().unwrap().is_dirty());
                    window.click("cancel-document", cx);
                }).unwrap();
                cx.run_until_parked();
            }
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.click("document-toggle-reading", cx);
                window.render_frame(cx);
                window.render_frame(cx);
                let doc = view.read(cx).document_pane.document_view.as_ref().unwrap();
                assert!(!doc.is_dirty());
                assert_eq!(doc.state.read(cx).text().to_string(), source);
                assert!(!doc.state.read(cx).focus_handle(cx).is_focused(window));
            }).unwrap();
        }
        cx.update_window(handle, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        view.update(cx, |app, _| app.terminals_state.owner.stop());
    }
}

/// Exercise delivery states without dispatching to the clipboard or an agent.
fn review_gallery(cx: &mut HeadlessAppContext, directory: &std::path::Path) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    for (material, name, backdrop, width) in [
        (Material::Glass, "review", 0x216bff, 900),
        (Material::Glass, "review", 0x216bff, 1440),
        (Material::Glass, "review-black", 0x000000, 900),
        (Material::Glass, "review-black", 0x000000, 1440),
        (Material::Glass, "review-white", 0xffffff, 900),
        (Material::Glass, "review-white", 0xffffff, 1440),
        (Material::Graphite, "review-graphite", 0x216bff, 900),
        (Material::Graphite, "review-graphite", 0x216bff, 1440),
    ] {
        let prefix = format!("{name}-{width}");
        let mut view = None;
        let handle = cx
            .open_window(
                size(px(width as f32), px(if width == 900 { 600. } else { 884. })),
                |window, cx| {
                    let app = cx.new(|cx| {
                        let mut app = workspace(material, width == 900, cx);
                        show_patch(&mut app);
                        app.files_panel.inspector_tab = InspectorTab::Changes;
                        app.diff_pane.open_diff = Some(("checkout".into(), None));
                        app.diff_pane
                            .expanded_diffs
                            .insert(("checkout".into(), "src/navigation.rs".into()));
                        let status = app.files_panel.git_status.get_mut("checkout").unwrap();
                        status.files.truncate(2);
                        status.files[0].additions = Some(1);
                        status.files[0].deletions = Some(1);
                        status.files[1].deletions = Some(0);
                        app
                    });
                    view = Some(app.clone());
                    cx.new(|cx| Root::new(app, window, cx).bg(rgb(backdrop)))
                },
            )
            .unwrap()
            .into();
        let view = view.unwrap();
        capture_frame(cx, handle, directory, &prefix, "outdated");
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(window.find("changes-copy-review").disabled(), Some(true));
            assert!(window.find("review-next").visible());
            assert_eq!(window.find("review-additions").label(), Some("7 additions"));
            assert_eq!(window.find("review-deletions").label(), Some("1 deletions"));
            assert!(
                window.find("changes-copy-review").bounds().right()
                    <= window.find("inspector-panel").bounds().right()
            );
            view.update(cx, |app, cx| {
                let note = &mut app.review.notes.get_mut("checkout").unwrap()[0];
                note.code = "    row.saturating_sub(1)\n}".into();
                note.code_hash = review_anchor_hash(&note.code);
                note.outdated = false;
                app.review.anchor_hashes.clear();
                cx.notify();
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "saved");
        if material == Material::Graphite {
            cx.update_window(handle, |_, window, cx| window.click("origin-crumb", cx))
                .unwrap();
            capture_frame(cx, handle, directory, &prefix, "origin");
            cx.update_window(handle, |_, window, cx| {
                assert!(window.find("crumb-menu-row-0").visible());
                window.press("escape", cx);
                window.render_frame(cx);
            })
            .unwrap();
        }
        cx.update_window(handle, |_, window, cx| {
            window.within(("new", 1usize)).hover("source", cx);
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "hover");
        let first = cx
            .update_window(handle, |_, window, cx| {
                use super::sidebar_tests::{pointer_down, pointer_move};
                let first = window.find(("review-new", 2usize)).bounds();
                let last = window.find(("review-new", 3usize)).bounds();
                pointer_down(window, first.center(), cx);
                pointer_move(window, last.center(), Some(MouseButton::Left), cx);
                window.render_frame(cx);
                assert_eq!(
                    window.find("review-range-preview").label(),
                    Some("new lines 2–3")
                );
                assert_eq!(window.find(("review-new", 2usize)).bounds(), first);
                assert!(view.read(cx).review.composer.is_none());
                first
            })
            .unwrap();
        capture_frame(cx, handle, directory, &prefix, "drag");
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(window.find(("review-new", 2usize)).bounds(), first);
            window.press("escape", cx);
            super::sidebar_tests::pointer_up(window, first.center(), cx);
            window.render_frame(cx);
            assert!(window.try_find("review-range-preview").is_none());
            window.click("review-next", cx);
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "current");
        cx.update_window(handle, |_, window, cx| {
            assert!(!window
                .find("changes-copy-review")
                .disabled()
                .unwrap_or_default());
            view.update(cx, |app, cx| {
                app.begin_review_note(
                    &DiffLineRange::new("src/navigation.rs", DiffSide::Modified, 3, 3),
                    window,
                    cx,
                );
                let input = app.review.composer.as_ref().unwrap().input.clone();
                input.update(cx, |input, cx| {
                    input.set_value("Add a test for the first row.", window, cx)
                });
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "single");
        cx.update_window(handle, |_, window, cx| {
            window.click("review-composer-range", cx);
            window.render_frame(cx);
            window.click("review-start-up", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("review-first-line").label(),
                Some("First line  2")
            );
            assert_eq!(
                window.find("review-last-line").label(),
                Some("Last line  3")
            );
            let start = window.find("review-first-line").bounds();
            let end = window.find("review-end-down").bounds();
            assert!(start.right() <= window.find("review-start-up").bounds().left());
            assert!(
                start.left() >= px(0.)
                    && end.right() <= window.viewport_size().width
                    && end.bottom() <= window.viewport_size().height
            );
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "range-menu");
        cx.update_window(handle, |_, window, cx| {
            window.press("escape", cx);
            window.render_frame(cx);
            let input = view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .input
                .clone();
            input.update(cx, |input, cx| input.set_value("", window, cx));
            window.render_frame(cx);
            window.click("review-insert-suggestion", cx);
            window.render_frame(cx);
            assert_eq!(window.find("save-review-note").disabled(), Some(true));
            input.update(cx, |input, cx| {
                input.set_value("    row.checked_sub(1).unwrap_or_default()\n}", window, cx)
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "suggestion");
        cx.update_window(handle, |_, window, cx| {
            let bounds = window.find("review-composer-card").bounds();
            for name in [
                "review-use-comment",
                "save-review-note",
                "review-draft-hint",
            ] {
                let item = window.find(name).bounds();
                assert!(
                    item.left() >= bounds.left()
                        && item.right() <= bounds.right()
                        && item.bottom() <= bounds.bottom(),
                    "{name} {item:?}"
                );
            }
            window.click("review-use-comment", cx);
            let input = view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .input
                .clone();
            input.update(cx, |input, cx| {
                input.set_value("Add a test for the first row.", window, cx)
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "draft");
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(
                window.find("review-note-count").label(),
                Some("Review notes: 1 saved · 1 included")
            );
            assert!(
                window.find("save-review-note").bounds().right()
                    <= window.find("inspector-panel").bounds().left()
            );
            assert!(window.try_find("review-draft-hint").is_none());
            assert_eq!(window.find("review-next").disabled(), Some(true));
            let range = window.find("review-composer-range");
            assert_eq!(range.label(), Some("new lines 2–3"));
            let card = window.find("review-composer-card").bounds();
            let controls = window.find("review-range-controls").bounds();
            assert!(controls.left() >= card.left() && controls.right() <= card.right());
            let hint = window.find("review-composer-save-shortcut").bounds();
            assert!(controls.right() <= hint.left() || controls.bottom() <= hint.top());
            for name in [
                "review-insert-suggestion",
                "cancel-review-note",
                "save-review-note",
            ] {
                let control = window.find(name).bounds();
                assert!(control.left() >= card.left() && control.right() <= card.right());
            }
            assert!(window.try_find("review-range-start").is_none());
            window.click("collapse-review-note", cx);
            window.render_frame(cx);
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "collapsed");
        cx.update_window(handle, |_, window, cx| {
            let row = window.find("resume-review-note");
            assert!(row.visible());
            assert!(row.bounds().right() <= window.find("inspector-panel").bounds().left());
            assert!(window.try_find("review-composer-card").is_none());
            window.click("resume-review-note", cx);
            window.render_frame(cx);
            window.click("cancel-review-note", cx);
            window.render_frame(cx);
            view.update(cx, |app, cx| {
                assert!(app.review.composer.is_none());
                assert_eq!(app.review.notes_for("checkout", None), 1);
                let id = app.review.notes["checkout"][0].id.clone();
                app.edit_review_note(&id, window, cx);
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "editing");
        cx.update_window(handle, |_, window, cx| {
            let draft = window.find("review-composer-card").bounds();
            let id = view.read(cx).review.notes["checkout"][0].id.clone();
            assert!(window.try_find(format!("review-card-{id}")).is_none());
            assert!(draft.size.width <= px(680.));
            assert!(window.find("review-draft-hint").visible());
            window.click("cancel-review-note", cx);
            window.render_frame(cx);
            view.update(cx, |app, cx| {
                assert!(app.review.composer.is_none());
                assert_eq!(app.review.notes_for("checkout", None), 1);
                let id = app.review.notes["checkout"][0].id.clone();
                app.request_delete_review_note("checkout", &id, cx);
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "delete");
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(
                window.find("review-delete-target").label(),
                Some("src/navigation.rs · new lines 2–3")
            );
            window.click("cancel-delete-review-note", cx);
            window.render_frame(cx);
            view.update(cx, |app, cx| {
                assert_eq!(app.review.notes_for("checkout", None), 1);

                app.files_panel
                    .git_status
                    .get_mut("checkout")
                    .unwrap()
                    .files[1]
                    .additions = None;
                app.review.exporting = true;
                cx.notify();
            });
        })
        .unwrap();
        capture_frame(cx, handle, directory, &prefix, "busy");
        cx.update_window(handle, |_, window, _| {
            assert!(window.try_find("review-additions").is_none());
            assert_eq!(window.find("review-primary-action").disabled(), Some(true));
            assert_eq!(window.find("changes-copy-review").disabled(), Some(true));
        })
        .unwrap();
        if name == "review" {
            view.update(cx, |app, cx| {
                app.review.exporting = false;
                let diff = app
                    .files_panel
                    .git_diff
                    .get_mut(&("checkout".into(), "src/navigation.rs".into()))
                    .unwrap();
                let tail = (4..=80)
                    .map(|n| format!("// Source line {n}\n"))
                    .collect::<String>();
                diff.revision = "context".into();
                diff.hunks.push(navigation::DiffHunk {
                    start_line: 1,
                    end_line: 3,
                });
                diff.syntax_sources = Some(["row - 1", "row.saturating_sub(1)"].map(|expr| {
                    format!("fn offset(row: usize) -> usize {{\n    {expr}\n}}\n{tail}").into()
                }));
                cx.notify();
            });
            capture_frame(cx, handle, directory, &prefix, "context");
            cx.update_window(handle, |_, window, cx| {
                let frame = window.find("review-toolbar").bounds();
                for id in ["diff-expand-context", "diff-collapse-context"] {
                    let control = window.find(id).bounds();
                    assert!(
                        control.left() >= frame.left()
                            && control.right() <= frame.right()
                            && control.bottom() <= frame.bottom(),
                        "{id}: {control:?}"
                    );
                }
                window.click("diff-expand-context", cx);
            })
            .unwrap();
            capture_frame(cx, handle, directory, &prefix, "full-context");
            cx.update_window(handle, |_, window, cx| {
                assert_eq!(window.find("diff-expand-context").disabled(), Some(true));
                window.click("diff-collapse-context", cx);
            })
            .unwrap();
        }
        cx.update_window(handle, |_, window, _| {
            window.remove_window();
        })
        .unwrap();
        cx.run_until_parked();
        view.update(cx, |app, _| app.terminals_state.owner.stop());
    }
}

/// Use the real path-derived checkout identity in a separate window so
/// that the scan passes the same ownership checks as a user's project.
fn file_gallery(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    for name in [
        "app/src/main.rs",
        "core/src/main.rs",
        "tools/main.rs",
        "docs/main.md",
    ] {
        let file = root.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "fixture").unwrap();
    }
    let mut repo = Repo::plain(&root, "fixture").unwrap();
    repo.name = "Atlas".into();
    let checkout = repo.checkouts[0].id.clone();
    let mut view = None;
    let handle = cx
        .open_window(size(px(900.), px(600.)), |window, cx| {
            let app = cx.new(|cx| {
                let mut app = TerminalWindow::empty(Default::default(), true, cx);
                app.navigation.merge(
                    navigation::OpenedDirectory {
                        repo,
                        checkout_id: checkout.clone(),
                    },
                    true,
                );
                let status = status_of(&[("app/src/main.rs", "A"), ("core/src/main.rs", "M")]);
                app.files_panel
                    .status_index
                    .insert(checkout.clone(), crate::inspector::status_index(&status));
                app.files_panel.file_entries.insert(
                    (checkout.clone(), String::new()),
                    vec![FileEntry {
                        name: "src".into(),
                        path: "src".into(),
                        directory: true,
                    }],
                );
                app.files_panel
                    .expanded_files
                    .insert((checkout.clone(), "src".into()));
                app.files_panel.file_entries.insert(
                    (checkout.clone(), "src".into()),
                    (0..80)
                        .map(|i| FileEntry {
                            name: format!("module_{i}.rs"),
                            path: format!("src/module_{i}.rs"),
                            directory: false,
                        })
                        .collect(),
                );
                app
            });
            view = Some(app.clone());
            cx.new(|cx| Root::new(app, window, cx))
        })
        .unwrap()
        .into();
    let view = view.unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.render_frame(cx);
        view.read(cx)
            .frame
            .files_scroll
            .set_offset(gpui_kit::point(px(0.), px(-260.)));
    })
    .unwrap();
    for enabled in [true, false] {
        view.update(cx, |app, cx| {
            app.files_panel.tree_sticky_scroll = enabled;
            cx.notify();
        });
        capture_frame(
            cx,
            handle,
            output,
            "sticky",
            if enabled { "on" } else { "off" },
        );
        cx.update_window(handle, |_, window, _| {
            assert_eq!(window.try_find("file-stack-name-src").is_some(), enabled);
        })
        .unwrap();
    }
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("inspector-find-files", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    for (state, term) in [("matches", "main"), ("empty", "zzz")] {
        cx.update_window(handle, |_, window, cx| window.input(term, cx))
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let ready = cx
                .update_window(handle, |_, window, cx| {
                    window.render_frame(cx);
                    if state == "matches" {
                        window.try_find("quick-file-3").is_some()
                    } else {
                        window
                            .try_find("quick-find-empty")
                            .is_some_and(|row| row.label() == Some("No matching files."))
                    }
                })
                .unwrap();
            if ready {
                break;
            }
            if std::time::Instant::now() >= deadline {
                let message = cx
                    .update_window(handle, |_, window, _| {
                        window
                            .try_find("quick-find-empty")
                            .and_then(|row| row.label().map(str::to_owned))
                    })
                    .unwrap();
                panic!("Find files: {state}: {message:?}");
            }
        }
        capture_frame(cx, handle, output, "find", state);
        if state == "matches" {
            cx.update_window(handle, |_, window, cx| {
                window.press("down", cx);
                window.render_frame(cx);
                assert_eq!(window.find("quick-file-1").bounds().size.height, px(26.));
            })
            .unwrap();
            capture_frame(cx, handle, output, "find", "next");
            let shot = cx.capture_screenshot(handle).unwrap();
            cx.update_window(handle, |_, window, cx| {
                let fill = crate::theme::Roles::of(cx).selected.to_rgb();
                for index in 0..2 {
                    let row = window.find(format!("quick-file-{index}")).bounds();
                    let scale = window.scale_factor();
                    let x = ((row.left().as_f32() + 4.) * scale) as u32;
                    let y = (row.center().y.as_f32() * scale) as u32;
                    let [r, g, b, _] = shot.get_pixel(x, y).0;
                    let highlighted = [r, g, b]
                        .into_iter()
                        .zip([fill.r, fill.g, fill.b])
                        .all(|(value, expected)| (f32::from(value) - 255. * expected).abs() < 2.);
                    assert_eq!(highlighted, index == 1, "visual selection on file {index}");
                }
            })
            .unwrap();
        }
    }
    cx.update_window(handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let app = view.read(cx);
        assert!(app.dialogs.command_palette.is_none());
        assert!(app.files_panel.selected_file.is_empty());
        window.remove_window();
    })
    .unwrap();
    cx.run_until_parked();
    view.update(cx, |app, _| app.terminals_state.owner.stop());
}

#[test]
#[ignore = "requires a Metal device; writes synthetic workspace captures under target/glass-lab"]
fn capture_workspace_surfaces() {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/glass-lab");
    std::fs::create_dir_all(&output).unwrap();
    let capture_dir = tempfile::Builder::new()
        .prefix("visual-")
        .tempdir_in(output)
        .unwrap();
    // Repeated verification can discard just this run's PNGs. Preserve
    // the normal gallery workflow and never remove another run's output.
    let output = if std::env::var_os("MUSTER_DISCARD_CAPTURES").as_deref()
        == Some(std::ffi::OsStr::new("1"))
    {
        eprintln!("Temporary captures: {}", capture_dir.path().display());
        capture_dir.path().to_path_buf()
    } else {
        let path = capture_dir.keep();
        eprintln!("Captures: {}", path.display());
        path
    };
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        load_fonts(cx);
        crate::theme::install_palette(cx, 14.);
    });
    start_gallery(&mut cx, &output);
    document_gallery(&mut cx, &output);
    review_gallery(&mut cx, &output);
    file_gallery(&mut cx, &output);
    for (width, height) in [(900, 600), (1440, 884)] {
        let mut dark_panel = None;
        for (name, material, backdrop) in [
            ("graphite", Material::Graphite, 0x000000),
            ("glass-black", Material::Glass, 0x000000),
            ("glass-white", Material::Glass, 0xffffff),
            ("glass-blue", Material::Glass, 0x216bff),
        ] {
            let mut view = None;
            let handle = cx
                .open_window(size(px(width as f32), px(height as f32)), |window, cx| {
                    let app = cx.new(|cx| workspace(material, width == 900, cx));
                    view = Some(app.clone());
                    // Replace only the compositor backdrop with a known solid color.
                    cx.new(|cx| Root::new(app, window, cx).bg(rgb(backdrop)))
                })
                .unwrap()
                .into();
            let view = view.unwrap();
            let mut session = None;
            for state in [
                "files",
                "changes",
                "stacked",
                "collapsed",
                "expanded",
                "editor-solid",
                "patch",
                "terminal",
            ] {
                cx.update_window(handle, |_, window, cx| match state {
                    "editor-solid" => view.update(cx, |app, cx| {
                        let mut appearance = app.frame.appearance;
                        appearance.editor_opacity = 100;
                        appearance.terminal_opacity = 93;
                        appearance.diff_opacity = 85;
                        app.apply_appearance(appearance, window, cx);
                    }),
                    "patch" => view.update(cx, |app, cx| {
                        show_patch(app);
                        cx.notify();
                    }),
                    "terminal" => view.update(cx, |app, cx| {
                        session = Some(show_terminal(app, &output, cx));
                        cx.notify();
                    }),
                    "changes" => window.click("inspector-changes", cx),
                    "stacked" => window.click("inspector-layout", cx),
                    "collapsed" | "expanded" => window.click("changes-review-toggle", cx),
                    _ => window.activate_window(),
                })
                .unwrap();
                for _ in 0..3 {
                    cx.run_until_parked();
                    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                        .unwrap();
                }
                let screenshot = cx.capture_screenshot(handle).unwrap();
                screenshot
                    .save(output.join(format!("{width}-{name}-{state}.png")))
                    .unwrap();
                let scale = cx
                    .update_window(handle, |_, window, _| window.scale_factor())
                    .unwrap();
                assert_eq!(
                    screenshot.dimensions(),
                    (
                        (width as f32 * scale) as u32,
                        (height as f32 * scale) as u32
                    )
                );
                let pixel = |x: u32, y: u32| {
                    screenshot
                        .get_pixel((x as f32 * scale) as u32, (y as f32 * scale) as u32)
                        .0
                };
                // The tab label and its hit target must stay together even
                // when the inspector moves from the right edge to the left.
                cx.update_window(handle, |_, window, cx| {
                    if matches!(state, "files" | "editor-solid" | "patch") {
                        let toolbar = window
                            .find(if state == "patch" {
                                "review-toolbar"
                            } else {
                                "document-header"
                            })
                            .bounds();
                        let surface = if state == "patch" {
                            window.find("review-patch").bounds()
                        } else {
                            let editor = &view
                                .read(cx)
                                .document_pane
                                .document_view
                                .as_ref()
                                .unwrap()
                                .state;
                            let input = window.find(("input", editor.entity_id())).bounds();
                            assert_eq!(
                                input.bottom(),
                                window.find("document-actions").bounds().top()
                            );
                            input
                        };
                        assert_eq!(surface.left(), toolbar.left());
                        assert_eq!(surface.right(), toolbar.right());
                        assert_eq!(surface.top(), toolbar.bottom());
                        let corner = pixel(
                            toolbar.left().as_f32() as u32 + 1,
                            toolbar.top().as_f32() as u32 + 1,
                        );
                        assert_eq!(
                            corner,
                            pixel(width / 2, height - 96),
                            "{width} {name} {state}: toolbar tint"
                        );
                    }
                    if state == "files" {
                        let marker = window.find("item-state-src/navigation.rs (note)").bounds();
                        let name = window.find("item-name-src/navigation.rs (note)").bounds();
                        let glyph = window
                            .find("item-review-icon-src/navigation.rs (note)")
                            .bounds();
                        assert!(name.right() <= marker.left() && marker.right() <= glyph.left());
                        assert!(glyph.right() <= window.find("navigation-panel").bounds().right());
                        let panel = window.find("inspector-panel").bounds();
                        let row = window.find("file-control:src/navigation.rs").bounds();
                        let counts = window.find("row-src/navigation.rs-del").bounds();
                        assert!(counts.right() < panel.right() && counts.left() > row.left());
                        assert!(
                            window
                                .find("file-name-src/workspace_configuration.rs")
                                .bounds()
                                .size
                                .width
                                > px(100.)
                        );
                    }
                    if state == "stacked" {
                        let heading = window.find("workspaces-heading").bounds();
                        let inspector = window.find("inspector-panel").bounds();
                        let top = heading.bottom().as_f32() as u32 - 1;
                        let bottom = (inspector.top() + heading.size.height).as_f32() as u32 - 1;
                        for x in [12, heading.right().as_f32() as u32 - 12] {
                            assert_ne!(pixel(x, top), pixel(x, top - 1), "missing sidebar border");
                            assert_eq!(
                                pixel(x, top),
                                pixel(x, bottom),
                                "{width} {name}: panel borders"
                            );
                        }
                    }
                    if state == "stacked" && width == 900 {
                        let file = window.find("change-control-src/navigation.rs").bounds();
                        let toggle = window.find("changes-review-toggle").bounds();
                        assert!(
                            file.bottom() <= toggle.top()
                                && toggle.bottom() <= window.viewport_size().height
                        );
                    }
                    let drag = window.find("titlebar-drag-space").bounds();
                    assert!(drag.size.width >= px(48.));
                    if width == 1440 {
                        let sidebar = window.find("navigation-panel").bounds();
                        let path = window.find("repo-crumb").bounds();
                        assert!((path.left() - sidebar.right()).as_f32().abs() <= 13.);
                    }
                    let fill = crate::theme::Roles::of(cx).selected.to_rgb();
                    for (tab, active) in [
                        ("inspector-files", state == "files"),
                        ("inspector-changes", state != "files"),
                    ] {
                        let bounds = window.find(tab).bounds();
                        let button = window.find(tab);
                        assert_eq!(button.selected(), Some(active));
                        assert_eq!(bounds.size.height, px(24.));
                        let [r, g, b, _] = pixel(
                            bounds.left().as_f32() as u32 + 5,
                            bounds.top().as_f32() as u32 + 3,
                        );
                        let marked = [r, g, b].into_iter().zip([fill.r, fill.g, fill.b]).all(
                            |(value, expected)| (f32::from(value) - expected * 255.).abs() < 2.,
                        );
                        assert_eq!(marked, active, "{tab} at {bounds:?}: {state}");
                    }
                })
                .unwrap();
                let panel = pixel(12, 310);
                assert_eq!(pixel(width / 2, 15), panel, "title and sidebar disagree");
                if matches!(name, "graphite" | "glass-white")
                    && matches!(state, "files" | "changes")
                {
                    let row = if state == "files" {
                        "file-control:src/navigation.rs"
                    } else {
                        "change-control-src/navigation.rs"
                    };
                    cx.update_window(handle, |_, window, cx| window.right_click(row, cx))
                        .unwrap();
                    capture_frame(
                        &mut cx,
                        handle,
                        &output,
                        &format!("{width}-{name}"),
                        &format!("{state}-path-menu"),
                    );
                    cx.update_window(handle, |_, window, cx| {
                        window.render_frame(cx);
                        for index in [0usize, 1, 3] {
                            let item = window.within("items").find(index);
                            let bounds = item.bounds();
                            assert!(
                                item.visible()
                                    && bounds.left() >= px(0.)
                                    && bounds.right() <= window.viewport_size().width
                                    && bounds.top() >= px(0.)
                                    && bounds.bottom() <= window.viewport_size().height,
                                "{state}: {bounds:?}"
                            );
                        }
                        window.press("escape", cx);
                        window.render_frame(cx);
                    })
                    .unwrap();
                    cx.run_until_parked();
                }
                if state == "files" && matches!(name, "graphite" | "glass-white") {
                    cx.update_window(handle, |_, window, cx| window.click("document-grammar", cx))
                        .unwrap();
                    capture_frame(
                        &mut cx,
                        handle,
                        &output,
                        &format!("{width}-{name}"),
                        "language",
                    );
                    cx.update_window(handle, |_, window, cx| {
                        assert!(window.find("document-grammar-search").visible());
                        assert_eq!(
                            window.find("document-grammar-list").bounds().size.height,
                            px(8. * 28.)
                        );
                        window.input("zzz-no-language", cx);
                    })
                    .unwrap();
                    capture_frame(
                        &mut cx,
                        handle,
                        &output,
                        &format!("{width}-{name}"),
                        "language-empty",
                    );
                    cx.update_window(handle, |_, window, cx| {
                        assert!(window.find("document-grammar-empty").visible());
                        assert!(window.try_find("document-grammar-auto").is_none());
                        window.press("escape", cx);
                        window.render_frame(cx);
                        assert!(window.try_find("document-grammar-list").is_none());
                    })
                    .unwrap();
                }
                if matches!(state, "files" | "changes") {
                    assert_eq!(pixel(width - 20, 310), panel, "inspector tint");
                }
                // Below the last change annotation, in the default canvas.
                let body = pixel(width / 2, height - 96);
                let opacity = match (material, state) {
                    (Material::Graphite, _) | (_, "editor-solid") => 100,
                    (_, "patch") => 85,
                    (_, "terminal") => 93,
                    _ => 90,
                };
                for (i, base) in [22, 24, 29].into_iter().enumerate() {
                    let channel = (backdrop >> (16 - i * 8)) & 255;
                    let expected = (base * opacity + channel * (100 - opacity)) / 100;
                    assert!(
                        body[i].abs_diff(expected as u8) <= 1,
                        "{name} {state}: {body:?}, expected channel {i} = {expected}"
                    );
                }
                if state == "files" {
                    assert_eq!(pixel(280, 310), body, "gutter must match the editor");
                    if name == "glass-black" {
                        dark_panel = Some(panel);
                    } else if name == "glass-white" {
                        assert_ne!(dark_panel, Some(panel), "backdrop cannot reach shell");
                    }
                    eprintln!("{width} {name} panel: {panel:?}, editor: {body:?}");
                }
            }
            if matches!(name, "graphite" | "glass-white") {
                gallery(&mut cx, handle, &view, &output, &format!("{width}-{name}"));
            }
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |app, cx| {
                    app.apply_appearance(Default::default(), window, cx);
                    app.open_settings_at(output.join("settings.json"), window, cx);
                });
                window.render_frame(cx);
                window.render_frame(cx);
                let footer = window.find("settings-apply").bounds();
                let diff = window.find("settings-diff-opacity").bounds();
                assert!(diff.bottom() <= footer.top());
                assert!(footer.bottom() <= window.viewport_size().height);
            })
            .unwrap();
            cx.capture_screenshot(handle)
                .unwrap()
                .save(output.join(format!("{width}-{name}-settings.png")))
                .unwrap();
            if name == "glass-white" {
                for mode in ["graphite", "glass"] {
                    cx.update_window(handle, |_, window, cx| {
                        window.click(format!("preview-{mode}"), cx);
                        window.render_frame(cx);
                        assert_eq!(view.read(cx).frame.material, material);
                    })
                    .unwrap();
                    cx.capture_screenshot(handle)
                        .unwrap()
                        .save(output.join(format!("{width}-{name}-draft-{mode}.png")))
                        .unwrap();
                }
            }
            if name == "glass-white" {
                let prefix = format!("{width}-{name}");
                for section in ["terminal", "editor", "review", "interface"] {
                    cx.update_window(handle, |_, window, cx| {
                        window.click(format!("settings-section-{section}"), cx)
                    })
                    .unwrap();
                    capture_frame(
                        &mut cx,
                        handle,
                        &output,
                        &prefix,
                        &format!("settings-{section}"),
                    );
                    cx.update_window(handle, |_, window, _| {
                        assert!(window.find("settings-heading").visible());
                        assert!(
                            window.find("settings-apply").bounds().bottom()
                                <= window.viewport_size().height
                        );
                    })
                    .unwrap();
                }
                cx.update_window(handle, |_, window, cx| {
                    window.click("settings-show-shortcuts", cx);
                })
                .unwrap();
                capture_frame(&mut cx, handle, &output, &prefix, "shortcuts");
                cx.update_window(handle, |_, window, cx| {
                    window.scroll(
                        "settings-shortcuts",
                        gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-600.))),
                        cx,
                    );
                })
                .unwrap();
                capture_frame(&mut cx, handle, &output, &prefix, "shortcuts-review");
                cx.update_window(handle, |_, window, cx| {
                    let shortcuts = window.find("settings-shortcuts");
                    assert!(shortcuts.visible());
                    let review = window.find("settings-shortcut-comment-start");
                    assert!(review.visible());
                    assert!(shortcuts.bounds().bottom() >= review.bounds().bottom());
                    window.press("escape", cx);
                    window.render_frame(cx);
                    assert!(window.find("settings-apply").visible());
                })
                .unwrap();
                view.update(&mut cx, |app, cx| {
                    app.dialogs.settings.as_mut().unwrap().error = Some("Settings were not saved. The directory is read-only. Check write access, then try again.".into());
                    cx.notify();
                });
                capture_frame(&mut cx, handle, &output, &prefix, "settings-error");
                cx.update_window(handle, |_, window, _| {
                    assert!(
                        window.find("settings-error").bounds().bottom()
                            <= window.find("settings-apply").bounds().top()
                    );
                })
                .unwrap();
            }
            if width == 1440 && name == "glass-white" {
                cx.update_window(handle, |_, window, cx| window.click("settings-cancel", cx))
                    .unwrap();
                cx.run_until_parked();
                let dir = tempfile::tempdir().unwrap();
                let extra = view.update(&mut cx, |app, cx| sidebar_fixture(app, dir.path(), cx));
                let deadline = std::time::Instant::now() + Duration::from_secs(8);
                while extra[0].status().pi_task.is_none() || extra[2].status().pi_task.is_none() {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "missing foreground status: {:?}, {:?}",
                        extra[0].status(),
                        extra[2].status()
                    );
                    std::thread::sleep(Duration::from_millis(25));
                }
                for state in ["expanded", "folded"] {
                    cx.update_window(handle, |_, window, cx| {
                        window.render_frame(cx);
                        if state == "folded" {
                            window.click("fold-checkout-fix", cx);
                        }
                        window.render_frame(cx);
                        window.render_frame(cx);
                        assert!(window.find("session-agent-build").visible());
                        let files = window.find("change-count-filter").bounds();
                        assert!(files.size.width > px(0.));
                        assert!(
                            files.left() >= window.find("checkout-name-filter").bounds().right()
                        );
                        assert!(window
                            .find(if state == "folded" {
                                "folded-pi-fix"
                            } else {
                                "session-agent-check"
                            })
                            .visible());
                    })
                    .unwrap();
                    cx.capture_screenshot(handle)
                        .unwrap()
                        .save(output.join(format!("sidebar-{state}.png")))
                        .unwrap();
                }
                session_gallery(&mut cx, handle, &view, &output);
                for child in extra {
                    child.close().wait().unwrap();
                }
            }
            cx.update_window(handle, |_, window, _| window.remove_window())
                .unwrap();
            cx.run_until_parked();
            session.unwrap().close().wait().unwrap();
            view.update(&mut cx, |app, _| app.terminals_state.owner.stop());
        }
    }
}

// ---------------------------------------------------------------------------
// README captures
// ---------------------------------------------------------------------------
//
// What the README shows: the app's own views, filled with a workspace shaped
// like one a person works in. Several worktrees, live sessions, a change set
// with more than one hunk, notes on it and a draft in progress. The content is
// still synthetic, and an offscreen capture has no window chrome and no
// desktop behind the material.

const FILTER_HUNK_ONE: &[(&str, &str)] = &[
    (
        " ",
        "/// Whether a path belongs in the results for this filter.",
    ),
    (
        " ",
        "pub fn matches(filter: &Filter, path: &Path) -> bool {",
    ),
    (" ", "    let name = path"),
    (" ", "        .file_name()"),
    (" ", "        .and_then(|name| name.to_str())"),
    (" ", "        .unwrap_or_default();"),
    ("-", "    name.contains(&filter.query)"),
    ("+", "    let haystack = if filter.case_sensitive {"),
    ("+", "        name.to_owned()"),
    ("+", "    } else {"),
    ("+", "        name.to_lowercase()"),
    ("+", "    };"),
    ("+", "    let needle = if filter.case_sensitive {"),
    ("+", "        filter.query.clone()"),
    ("+", "    } else {"),
    ("+", "        filter.query.to_lowercase()"),
    ("+", "    };"),
    ("+", "    haystack.contains(&needle)"),
    (" ", "}"),
];

const FILTER_HUNK_TWO: &[(&str, &str)] = &[
    (
        " ",
        "pub fn rank(filter: &Filter, paths: &[PathBuf]) -> Vec<usize> {",
    ),
    (" ", "    let mut scored: Vec<(usize, usize)> = paths"),
    (" ", "        .iter()"),
    (" ", "        .enumerate()"),
    (
        "-",
        "        .map(|(index, path)| (index, score(filter, path)))",
    ),
    ("+", "        .filter(|(_, path)| matches(filter, path))"),
    (
        "+",
        "        .map(|(index, path)| (index, score(filter, path)))",
    ),
    (" ", "        .collect();"),
    (
        " ",
        "    scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));",
    ),
    (
        " ",
        "    scored.into_iter().map(|(index, _)| index).collect()",
    ),
    (" ", "}"),
];

const LIB_HUNK: &[(&str, &str)] = &[
    (" ", "pub mod filter;"),
    (" ", "pub mod ranking;"),
    ("+", "pub mod search;"),
    (" ", ""),
    (" ", "pub use filter::{matches, rank, Filter};"),
    ("+", "pub use search::{quick_find, FindOptions};"),
];

const SEARCH_HUNK: &[(&str, &str)] = &[
    ("+", "use atlas::filter::{matches, Filter};"),
    ("+", "use std::path::Path;"),
    ("+", ""),
    ("+", "#[test]"),
    ("+", "fn case_insensitive_by_default() {"),
    (
        "+",
        "    let filter = Filter { query: \"NAV\".into(), case_sensitive: false };",
    ),
    (
        "+",
        "    assert!(matches(&filter, Path::new(\"src/navigation.rs\")));",
    ),
    ("+", "}"),
    ("+", ""),
    ("+", "#[test]"),
    ("+", "fn an_empty_query_matches_nothing() {"),
    (
        "+",
        "    let filter = Filter { query: String::new(), case_sensitive: false };",
    ),
    (
        "+",
        "    assert!(!matches(&filter, Path::new(\"src/navigation.rs\")));",
    ),
    ("+", "}"),
];

const README_HUNK: &[(&str, &str)] = &[
    (" ", "## Install"),
    (" ", ""),
    ("-", "Run `cargo install atlas` and open the app."),
    (
        "+",
        "Download the DMG or the DEB for your platform, then open the app.",
    ),
    ("+", ""),
    (
        "+",
        "A folder that is not a Git repository works too: open it and start",
    ),
    ("+", "a terminal in it."),
    (" ", ""),
    (" ", "## Getting started"),
];

const CHECKLIST: &str = r#"# Review checklist

What to look at before a change goes back to the agent.

## Before reading the diff

- The change set is measured from `main`, not from the working tree.
- Generated files are not in it.
- The branch has the commits you expect, and no merge from `main` that
  would hide the diff.

## While reading

1. Read the tests first. A change without a test needs a reason.
2. Check the failure path, not only the happy path.
3. Look for allocations inside a loop over the whole tree.

## Rust specifics

```rust
fn matches(filter: &Filter, path: &Path) -> bool {
    let name = path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    name.contains(&filter.query)
}
```

A note whose lines are no longer in the diff is marked outdated. Accept it to
keep the text, or delete it and write the comment again against the lines that
are there now.

## Sending it back

Export the notes as Markdown, or copy the review from the toolbar, and paste
the result into the agent's terminal.
"#;

/// A `cargo` that prints a finished test run instead of building anything, so
/// the terminal pane shows a transcript rather than an empty prompt.
const CARGO_FIXTURE: &str = r#"#!/bin/sh
printf '\033[1;32m   Compiling\033[0m atlas-core v0.4.2\n'
printf '\033[1;32m   Compiling\033[0m atlas v0.4.2 (/Users/dev/code/atlas-worktrees/quick-find)\n'
printf '    \033[1;32mFinished\033[0m `test` profile [unoptimized + debuginfo] target(s) in 6.42s\n'
printf '     \033[1;32mRunning\033[0m unittests src/lib.rs (target/debug/deps/atlas-8f3c1a2b)\n'
printf '\n'
printf 'running 6 tests\n'
printf 'test filter::matches::case_insensitive ... \033[32mok\033[0m\n'
printf 'test filter::matches::empty_query ... \033[32mok\033[0m\n'
printf 'test filter::rank::keeps_input_order_on_ties ... \033[32mok\033[0m\n'
printf 'test filter::rank::skips_unmatched_rows ... \033[32mok\033[0m\n'
printf 'test search::prefix_wins_over_substring ... \033[32mok\033[0m\n'
printf 'test search::unicode_paths ... \033[32mok\033[0m\n'
printf 'test result: \033[1;32mok\033[0m. 6 passed; 0 failed; 0 ignored; finished in 0.31s\n'
printf '\n'
printf '   \033[1;32mDoc-tests\033[0m atlas\n'
printf '\n'
printf 'running 2 tests\n'
printf 'test filter::matches ... \033[32mok\033[0m\n'
printf 'test search::quick_find ... \033[32mok\033[0m\n'
printf 'test result: \033[1;32mok\033[0m. 2 passed; 0 failed; 0 ignored; finished in 0.12s\n'
"#;

const PROMPT: &str = "\u{1b}[1;34mdev@macbook\u{1b}[0m:\u{1b}[1;32mquick-find\u{1b}[0m% ";

/// One changed file, with the patch the reader will parse.
struct ReadmeChange {
    path: &'static str,
    status: &'static str,
    patch: String,
    total_lines: usize,
    additions: u64,
    deletions: u64,
}

/// One unified hunk whose header counts come from its own rows, so the line
/// numbers a note anchors to cannot drift from the patch a fixture prints.
fn diff_hunk(old_start: usize, new_start: usize, rows: &[(&str, &str)]) -> String {
    let (mut old, mut new) = (0usize, 0usize);
    let mut body = String::new();
    for (mark, text) in rows {
        match *mark {
            " " => {
                old += 1;
                new += 1;
            }
            "-" => old += 1,
            "+" => new += 1,
            other => panic!("a diff row is context, added or removed, not {other:?}"),
        }
        body.push_str(mark);
        body.push_str(text);
        body.push('\n');
    }
    format!("@@ -{old_start},{old} +{new_start},{new} @@\n{body}")
}

/// The new-side line number the first row holding `needle` sits on.
fn new_line_number(rows: &[(&str, &str)], new_start: usize, needle: &str) -> usize {
    let mut line = new_start;
    for (mark, text) in rows {
        if matches!(*mark, " " | "+") {
            if text.contains(needle) {
                return line;
            }
            line += 1;
        }
    }
    panic!("no diff row holds {needle:?}");
}

/// Added and removed rows, which is what Git's `--numstat` counts.
fn hunk_counts(rows: &[(&str, &str)]) -> (u64, u64) {
    let added = rows.iter().filter(|(mark, _)| *mark == "+").count() as u64;
    let removed = rows.iter().filter(|(mark, _)| *mark == "-").count() as u64;
    (added, removed)
}

fn readme_patch(path: &str, old: &str, new: &str, hunks: &[String]) -> String {
    let mut patch = format!("diff --git a/{path} b/{path}\n--- {old}\n+++ {new}\n");
    for hunk in hunks {
        patch.push_str(hunk);
    }
    patch
}

fn readme_changes() -> Vec<ReadmeChange> {
    let (one_added, one_removed) = hunk_counts(FILTER_HUNK_ONE);
    let (two_added, two_removed) = hunk_counts(FILTER_HUNK_TWO);
    let (lib_added, lib_removed) = hunk_counts(LIB_HUNK);
    let (search_added, search_removed) = hunk_counts(SEARCH_HUNK);
    let (readme_added, readme_removed) = hunk_counts(README_HUNK);
    vec![
        ReadmeChange {
            path: "src/filter.rs",
            status: "M",
            patch: readme_patch(
                "src/filter.rs",
                "a/src/filter.rs",
                "b/src/filter.rs",
                &[
                    diff_hunk(12, 12, FILTER_HUNK_ONE),
                    diff_hunk(24, 34, FILTER_HUNK_TWO),
                ],
            ),
            total_lines: 64,
            additions: one_added + two_added,
            deletions: one_removed + two_removed,
        },
        ReadmeChange {
            path: "src/lib.rs",
            status: "M",
            patch: readme_patch(
                "src/lib.rs",
                "a/src/lib.rs",
                "b/src/lib.rs",
                &[diff_hunk(1, 1, LIB_HUNK)],
            ),
            total_lines: 41,
            additions: lib_added,
            deletions: lib_removed,
        },
        ReadmeChange {
            path: "tests/search.rs",
            status: "A",
            patch: readme_patch(
                "tests/search.rs",
                "/dev/null",
                "b/tests/search.rs",
                &[diff_hunk(0, 1, SEARCH_HUNK)],
            ),
            total_lines: 14,
            additions: search_added,
            deletions: search_removed,
        },
        ReadmeChange {
            path: "README.md",
            status: "M",
            patch: readme_patch(
                "README.md",
                "a/README.md",
                "b/README.md",
                &[diff_hunk(8, 8, README_HUNK)],
            ),
            total_lines: 38,
            additions: readme_added,
            deletions: readme_removed,
        },
    ]
}

/// The change set of one checkout, as Git would have reported it, and the
/// patches the reader draws from.
fn install_changes(app: &mut TerminalWindow, checkout: &str, changes: &[ReadmeChange]) {
    let mut status = navigation::GitStatus {
        branch: Some("feat/quick-find".into()),
        head: Some("4f2c9ab".into()),
        default_branch: "main".into(),
        requested_origin: navigation::DiffOrigin::DefaultBranch,
        origin: navigation::DiffOrigin::DefaultBranch,
        ahead_count: Some(3),
        files: Vec::new(),
    };
    let (mut additions, mut deletions) = (0u64, 0u64);
    for change in changes {
        additions += change.additions;
        deletions += change.deletions;
        status.files.push(navigation::ChangedFile {
            path: change.path.into(),
            old_path: None,
            status: change.status.into(),
            additions: Some(change.additions),
            deletions: Some(change.deletions),
        });
        app.files_panel.git_diff.insert(
            (checkout.to_owned(), change.path.to_owned()),
            navigation::FileDiff {
                path: change.path.into(),
                patch: change.patch.clone(),
                syntax_sources: None,
                revision: format!("readme-{}", change.path),
                hunks: Vec::new(),
                total_lines: change.total_lines,
                is_binary: false,
                image: None,
                large: false,
                too_large: false,
                symlink_target: None,
            },
        );
    }
    app.files_panel
        .status_index
        .insert(checkout.to_owned(), crate::inspector::status_index(&status));
    app.files_panel.diff_totals.insert(
        checkout.to_owned(),
        DiffTotals {
            additions,
            deletions,
        },
    );
    app.files_panel
        .git_status
        .insert(checkout.to_owned(), status);
}

fn write_cargo_fixture(root: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(&cargo, CARGO_FIXTURE).unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A shell in the lab directory, with the fixture's own `PATH`, prompt and
/// home. Never the reader's shell, startup files or a real build.
fn readme_shell(
    app: &TerminalWindow,
    root: &std::path::Path,
    id: &str,
    prompt: &str,
    interactive: bool,
) -> TerminalSession {
    let mut config =
        TerminalSessionConfig::new(id.to_owned(), root.into(), 96, 30, Some("/bin/sh".into()));
    config.args = Some(if interactive {
        vec!["-i".into()]
    } else {
        Vec::new()
    });
    config.status_interval = Duration::from_millis(20);
    config.env.push(("HOME".into(), root.as_os_str().into()));
    config.env.push((
        "PATH".into(),
        format!("{}:/usr/bin:/bin", root.join("bin").display()).into(),
    ));
    config.env.push(("PS1".into(), prompt.into()));
    let session =
        TerminalSession::spawn(app.terminals_state.owner.backend().clone(), config).unwrap();
    session.start_at(96, 30).unwrap();
    session
}

fn readme_register(
    app: &mut TerminalWindow,
    session: &TerminalSession,
    id: &str,
    name: &str,
    checkout: &str,
    cx: &mut Context<TerminalWindow>,
) {
    let shell = Arc::new(OwnedShell {
        session: session.clone(),
        metrics: Arc::new(Mutex::new(UNMEASURED_CELL)),
    });
    let view = cx.new(|cx| TerminalView::in_workspace(session.clone(), shell.metrics.clone(), cx));
    app.terminals_state.terminals.insert(
        id.to_owned(),
        LiveTerminal {
            checkout_id: checkout.into(),
            view,
            shell,
        },
    );
    assert!(app.navigation.add_session(
        Session {
            id: id.to_owned(),
            name: name.into(),
            checkout_id: checkout.into(),
            created_at: "fixture".into(),
            session_type: SessionType::Shell,
            status: SavedSessionStatus::Active,
        },
        Some(app.navigation.revision),
    ));
}

fn wait_for_terminal_text(session: &TerminalSession, needle: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let printed = session.snapshot().rows.iter().any(|row| {
            row.cells
                .iter()
                .map(|cell| cell.c)
                .collect::<String>()
                .contains(needle)
        });
        if printed {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the terminal never printed {needle:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for_pi(session: &TerminalSession) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while session.status().pi_task.is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "no foreground status: {:?}",
            session.status()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Two repositories and three checkouts, the way a working week leaves them:
/// the primary checkout, a feature worktree with a change set on it, a second
/// worktree, and two repositories folded away.
fn readme_workspace(cx: &mut Context<TerminalWindow>) -> TerminalWindow {
    let mut app = TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
    crate::theme::apply_overlay_material(Material::Graphite, cx);
    app.frame.system_material = Material::Graphite;
    app.frame.material = Material::Graphite;

    let checkout = |id: &str, path: &str, branch: &str, primary: bool, changed: u32| Checkout {
        id: id.into(),
        repo_id: "atlas".into(),
        path: path.into(),
        canonical_path: path.into(),
        is_primary: primary,
        branch: Some(branch.into()),
        head: Some("4f2c9ab".into()),
        ahead_of_default: Some(if primary { 0 } else { 3 }),
        changed_files: changed,
        is_missing: false,
        sessions: Vec::new(),
    };
    let repo = Repo {
        id: "atlas".into(),
        kind: RepoKind::Git,
        name: "atlas".into(),
        root: "/Users/dev/code/atlas".into(),
        default_branch: Some("main".into()),
        branches: vec!["main".into(), "feat/quick-find".into(), "fix/scroll".into()],
        created_at: "fixture".into(),
        last_opened_at: "fixture".into(),
        checkouts: vec![
            checkout("main", "/Users/dev/code/atlas", "main", true, 0),
            checkout(
                "filter",
                "/Users/dev/code/atlas-worktrees/quick-find",
                "feat/quick-find",
                false,
                4,
            ),
            checkout(
                "fix",
                "/Users/dev/code/atlas-worktrees/scroll",
                "fix/scroll",
                false,
                2,
            ),
        ],
    };
    app.navigation.merge(
        navigation::OpenedDirectory {
            repo,
            checkout_id: "filter".into(),
        },
        true,
    );

    for (id, root) in [
        ("payments-api", "/Users/dev/code/payments-api"),
        ("atlas-docs", "/Users/dev/code/atlas-docs"),
    ] {
        let repo = Repo {
            id: id.into(),
            kind: RepoKind::Git,
            name: id.into(),
            root: root.into(),
            default_branch: Some("main".into()),
            branches: vec!["main".into()],
            created_at: "fixture".into(),
            last_opened_at: "fixture".into(),
            checkouts: vec![Checkout {
                id: format!("{id}-main"),
                repo_id: id.into(),
                path: root.into(),
                canonical_path: root.into(),
                is_primary: true,
                branch: Some("main".into()),
                head: Some("9c1d0fe".into()),
                ahead_of_default: Some(0),
                changed_files: 0,
                is_missing: false,
                sessions: Vec::new(),
            }],
        };
        app.navigation.folded_repos.insert(id.into());
        app.navigation.repos.push(repo);
    }

    let tree: [(&str, &[(&str, bool)]); 4] = [
        (
            "",
            &[
                ("src", true),
                ("tests", true),
                ("docs", true),
                ("Cargo.toml", false),
                ("Cargo.lock", false),
                ("README.md", false),
            ],
        ),
        (
            "src",
            &[
                ("filter.rs", false),
                ("lib.rs", false),
                ("ranking.rs", false),
                ("search.rs", false),
            ],
        ),
        ("tests", &[("search.rs", false), ("ranking.rs", false)]),
        ("docs", &[("review-checklist.md", false)]),
    ];
    for (folder, entries) in tree {
        let key = ("filter".to_owned(), folder.to_owned());
        if !folder.is_empty() {
            app.files_panel.expanded_files.insert(key.clone());
        }
        app.files_panel.file_entries.insert(
            key,
            entries
                .iter()
                .map(|(name, directory)| FileEntry {
                    name: (*name).into(),
                    path: if folder.is_empty() {
                        (*name).to_owned()
                    } else {
                        format!("{folder}/{name}")
                    },
                    directory: *directory,
                })
                .collect(),
        );
    }

    app.files_panel.git_status_running.insert("filter".into());
    app.files_panel.diff_totals.insert(
        "fix".into(),
        DiffTotals {
            additions: 18,
            deletions: 4,
        },
    );
    app
}

/// A range of one file and the text a reviewer writes on it.
struct ReadmeDraft<'a> {
    path: &'a str,
    start: usize,
    end: usize,
    text: &'a str,
}

fn readme_open_draft(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    draft: &ReadmeDraft<'_>,
) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let ReadmeDraft {
        path, start, end, ..
    } = *draft;
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new(path.to_owned(), DiffSide::Modified, start, end),
                window,
                cx,
            );
            assert!(
                app.review.composer.is_some(),
                "no composer for {path} lines {start}-{end}"
            );
        });
    })
    .unwrap();
}

/// Write the draft's text and save it, so the note carries what the reader
/// wrote rather than what a fixture typed into the model.
fn readme_note(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    draft: &ReadmeDraft<'_>,
) {
    readme_open_draft(cx, handle, view, draft);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| {
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value(draft.text, window, cx));
            app.save_review_note(cx);
        });
    })
    .unwrap();
}

/// The same, for a replacement. `save` leaves the draft open when it is false.
fn readme_suggestion(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    draft: &ReadmeDraft<'_>,
    save: bool,
) {
    readme_open_draft(cx, handle, view, draft);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| app.suggest_review_changes(window, cx));
        window.render_frame(cx);
        view.update(cx, |app, cx| {
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value(draft.text, window, cx));
            if save {
                app.save_review_note(cx);
            }
        });
    })
    .unwrap();
}

#[test]
#[ignore = "requires a Metal device; writes the README captures under target/readme"]
fn capture_readme_surfaces() {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/readme");
    std::fs::create_dir_all(&output).unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        load_fonts(cx);
        crate::theme::install_palette(cx, 14.);
    });

    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().canonicalize().unwrap();
    write_cargo_fixture(&root);
    std::os::unix::fs::symlink("/bin/sh", root.join("pi")).unwrap();

    let mut view = None;
    let handle: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(1440.), px(884.)), |window, cx| {
            let app = cx.new(readme_workspace);
            view = Some(app.clone());
            cx.new(|cx| Root::new(app, window, cx))
        })
        .unwrap()
        .into();
    let view = view.unwrap();

    let (pi, build, tests) = view.update(&mut cx, |app, cx| {
        let pi = readme_shell(app, &root, "pi", "", false);
        pi.send_text(
            "./pi -c 'while :; do printf \"\\033]7501;state=working\\007\"; sleep 0.1; done'\n",
        )
        .unwrap();
        readme_register(app, &pi, "pi", "Pi", "filter", cx);
        let build = readme_shell(app, &root, "build", PROMPT, true);
        readme_register(app, &build, "build", "Build", "filter", cx);
        let tests = readme_shell(app, &root, "tests", "", false);
        readme_register(app, &tests, "tests", "Test suite", "fix", cx);
        assert!(app.navigation.select_session("build"));
        (pi, build, tests)
    });
    wait_for_pi(&pi);

    // Reviewing the feature worktree's change set.
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |app, cx| {
            install_changes(app, "filter", &readme_changes());
            app.files_panel.inspector_tab = InspectorTab::Changes;
            app.diff_pane.open_diff = Some(("filter".into(), None));
            for path in ["src/filter.rs", "src/lib.rs"] {
                app.diff_pane
                    .expanded_diffs
                    .insert(("filter".into(), path.into()));
            }
            cx.notify();
        });
    })
    .unwrap();
    capture_frame(&mut cx, handle, &output, "readme", "changes");

    let name_row = new_line_number(FILTER_HUNK_ONE, 12, "let name = path");
    let match_row = new_line_number(FILTER_HUNK_ONE, 12, "haystack.contains");
    let skip_row = new_line_number(FILTER_HUNK_TWO, 34, ".filter(|(_, path)|");
    let export_row = new_line_number(LIB_HUNK, 1, "pub use search::");

    readme_note(
        &mut cx,
        handle,
        &view,
        &ReadmeDraft {
            path: "src/filter.rs",
            start: name_row,
            end: name_row + 3,
            text: "Can we skip paths without a file name here?",
        },
    );
    readme_suggestion(
        &mut cx,
        handle,
        &view,
        &ReadmeDraft {
            path: "src/filter.rs",
            start: skip_row,
            end: skip_row,
            text: "        .filter(|(_, path)| path.is_file() && matches(filter, path))",
        },
        true,
    );
    readme_note(
        &mut cx,
        handle,
        &view,
        &ReadmeDraft {
            path: "src/lib.rs",
            start: export_row,
            end: export_row,
            text: "Do callers need FindOptions at the crate root?",
        },
    );
    readme_suggestion(
        &mut cx,
        handle,
        &view,
        &ReadmeDraft {
            path: "src/filter.rs",
            start: match_row,
            end: match_row,
            text: "    !needle.is_empty() && haystack.contains(&needle)",
        },
        false,
    );
    capture_frame(&mut cx, handle, &output, "readme", "review");

    // The same worktree, working: a terminal running the test suite.
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |app, cx| {
            app.diff_pane.open_diff = None;
            app.clear_document(cx);
            app.files_panel.inspector_tab = InspectorTab::Files;
            assert!(app.navigation.select_session("build"));
            cx.notify();
        });
    })
    .unwrap();
    capture_frame(&mut cx, handle, &output, "readme", "terminal-idle");
    wait_for_terminal_text(&build, "quick-find");
    build.send_text("cargo test --workspace\n").unwrap();
    wait_for_terminal_text(&build, "finished in 0.12s");
    capture_frame(&mut cx, handle, &output, "readme", "terminal");

    // Reading a document beside the file tree.
    view.update(&mut cx, |app, cx| {
        let path = "docs/review-checklist.md";
        app.clear_document(cx);
        app.document_pane.document_target = Some(("filter".into(), path.into()));
        app.files_panel
            .selected_file
            .insert("filter".into(), path.into());
        app.document_pane.open_document = Some((
            "filter".into(),
            DocumentPreview::Text(FilePreview {
                path: path.into(),
                text: CHECKLIST.into(),
            }),
        ));
        app.navigation.pin_view(ViewPin {
            checkout_id: "filter".into(),
            kind: ViewKind::Preview,
            path: Some(path.into()),
        });
        cx.notify();
    });
    capture_frame(&mut cx, handle, &output, "readme", "markdown");
    for (layout, compact) in [("tree", false), ("compact", true)] {
        view.update(&mut cx, |app, cx| {
            app.switch_sidebar_view(true);
            app.frame.appearance.compact_open_items = compact;
            app.navigation.pin_view(ViewPin {
                checkout_id: "filter".into(),
                kind: ViewKind::Diff,
                path: None,
            });
            cx.notify();
        });
        capture_frame(&mut cx, handle, &output, "open", layout);
    }

    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    for session in [pi, build, tests] {
        session.close().wait().unwrap();
    }
    view.update(&mut cx, |app, _| app.terminals_state.owner.stop());
}
