//! Offscreen Metal capture of the real workspace, not the desktop or a mock UI.
use super::*;
use crate::material::Material;
use gpui_kit::{base::Root, rgb, HeadlessAppContext};
use muster_core::files::{FileEntry, FilePreview};
use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};

fn workspace(material: Material, narrow: bool, cx: &mut Context<TerminalWindow>) -> TerminalWindow {
    // No startup, login shell, services, state writer or Git discovery.
    let mut app = TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
    app.agent_watch.service_home = None;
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
    app.view_pin = Some(ViewPin {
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
    let mut status = status_of(&[(file, "M"), ("README.md", "A")]);
    status.files[0].additions = Some(36);
    status.files[0].deletions = Some(8);
    status.files[1].additions = Some(6);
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
    app.view_pin = None;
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

/// Time the request-to-layout path separately from PNG I/O and GPU
/// readback. This is not an estimate of display refresh rate.
fn measure_focus_toggle(
    cx: &mut HeadlessAppContext,
    handle: gpui_kit::AnyWindowHandle,
    prefix: &str,
) {
    let mut samples = [std::time::Duration::ZERO; 40];
    for (i, duration) in samples.iter_mut().enumerate() {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let started = std::time::Instant::now();
            window.click("toggle-panels", cx);
            window.render_frame(cx);
            *duration = started.elapsed();
            assert_eq!(window.try_find("navigation-panel").is_some(), i % 2 != 0);
        })
        .unwrap();
    }
    samples.sort_unstable();
    eprintln!(
        "{prefix}: toggle + layout (40) p50={:?} p95={:?}",
        samples[19], samples[37]
    );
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
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
        cx.capture_screenshot(handle)
            .unwrap()
            .save(directory.join(format!("{prefix}-{state}.png")))
            .unwrap();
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
    cx.update_window(handle, |_, window, cx| {
        let submit = window.find("worktree-create").bounds();
        assert!(submit.bottom() <= window.viewport_size().height);
        window.click("worktree-cancel", cx);
    })
    .unwrap();
    for (state, path, text) in [
        ("markdown", "README.md", "# Atlas\n\nA workspace for Git and terminals.\n\n## Open a workspace\n\nChoose **Open directory**, then start a terminal.\n\n```sh\ncargo test --workspace\n```\n\n## Keyboard shortcuts\n\n- Toggle panels\n- Open commands\n"),
        ("table", "benchmarks.csv", "Case,Files,Matches,Mean (ms),P95 (ms)\nExact match,1000,8,0.23,0.35\nPrefix,1000,120,0.41,0.52\nUTF-8,1000,18,0.33,0.54\nNested folders,10000,74,1.62,2.95\n"),
    ] {
        view.update(cx, |app, cx| {
            assert!(app.dialogs.worktree.is_none());
            app.document_pane.document_request += 1;
            app.document_pane.open_document = Some(("checkout".into(), DocumentPreview::Text(FilePreview {
                path: path.into(), text: text.into(),
            })));
            app.view_pin = Some(ViewPin {checkout_id: "checkout".into(), kind: ViewKind::Preview, path: Some(path.into())});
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

#[test]
#[ignore = "requires a Metal device; writes synthetic workspace captures under target/glass-lab"]
fn capture_workspace_surfaces() {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/glass-lab");
    std::fs::create_dir_all(&output).unwrap();
    let output = tempfile::Builder::new()
        .prefix("visual-")
        .tempdir_in(output)
        .unwrap()
        .keep();
    eprintln!("Captures: {}", output.display());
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
            cx.update_window(handle, |_, window, _| window.remove_window())
                .unwrap();
            cx.run_until_parked();
            session.unwrap().close().wait().unwrap();
            view.update(&mut cx, |app, _| app.terminals_state.owner.stop());
        }
    }
}
