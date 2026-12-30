//! Integration tests draw the production sidebar and dispatch real pointer/key events.

use std::{cell::RefCell, process::Command, rc::Rc};

use super::*;
use crate::sidebar::{HEADING_NAME_SIZE, HEADING_PATH_SIZE};
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, App, InputEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, TestAppContext, Window,
};
use tempfile::TempDir;
#[path = "inspector_tests.rs"]
mod inspector_tests;
mod review_draft_tests {
    use super::*;
    use crate::command_palette::PaletteAction;

    async fn start_note(
        fixture: &GitFixture,
        checkout: &str,
        root: &Path,
        cx: &mut TestAppContext,
    ) {
        std::fs::write(root.join("review.txt"), "one\ntwo\n").unwrap();
        fixture.view.update(cx, |app, cx| {
            assert!(app.navigation.select_checkout(checkout));
            app.open_changes(checkout, Some("review.txt".into()), cx);
        });
        cx.wait_for(fixture.handle, Duration::from_secs(20), |window, _| {
            window.try_find(("review-new", 1usize)).is_some()
        })
        .await;
        cx.update_window(fixture.handle, |_, window, cx| {
            window.click(("review-new", 1usize), cx);
            window.render_frame(cx);
            window.input("Still writing", cx);
            assert_eq!(
                fixture
                    .view
                    .read(cx)
                    .review
                    .composer
                    .as_ref()
                    .unwrap()
                    .checkout_id,
                checkout
            );
        })
        .unwrap();
    }

    fn ask_to_discard(fixture: &GitFixture, cx: &mut TestAppContext) {
        for step in 0..3 {
            cx.update_window(fixture.handle, |_, window, cx| {
                window.render_frame(cx);
                match step {
                    0 => window.click("titlebar-commands", cx),
                    1 => window.input("discard review draft", cx),
                    _ => window.press("enter", cx),
                }
            })
            .unwrap();
            cx.run_until_parked();
        }
        assert!(confirmation_open(fixture.handle, cx));
    }

    #[gpui_kit::test]
    async fn reverted_file_needs_consent_before_archive_and_another_note(cx: &mut TestAppContext) {
        let fixture = open_git(cx);
        let (linked, root) = add_worktree(&fixture, cx);
        start_note(&fixture, &linked, &root, cx).await;
        cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
            .unwrap();
        std::fs::remove_file(root.join("review.txt")).unwrap();
        forget_status(&fixture, &[&linked], cx);
        fixture
            .view
            .update(cx, |app, cx| app.open_changes(&linked, None, cx));
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .git_status
                .get(&linked)
                .is_some_and(|status| status.files.is_empty())
        })
        .await;
        ask_to_discard(&fixture, cx);
        answer_confirmation(fixture.handle, "Cancel", cx);
        fixture.view.read_with(cx, |app, cx| {
            let draft = app.review.draft_in(&linked).unwrap();
            assert!(draft.collapsed);
            assert_eq!(draft.input.read(cx).value().as_str(), "Still writing");
            assert!(app.check_worktree_drafts(&linked).is_err());
        });
        // A draft may also have been left expanded when the patch disappeared.
        fixture.view.update(cx, |app, _| {
            app.review.composer.as_mut().unwrap().collapsed = false
        });
        ask_to_discard(&fixture, cx);
        answer_confirmation(fixture.handle, "Discard draft", cx);
        fixture.view.update(cx, |app, cx| {
            assert!(PaletteAction::DiscardReviewDraft.target(app).is_none());
            assert!(!app.navigation.archived.contains(&linked));
            app.close_diff();
            assert!(app.navigation.select_checkout(&fixture.checkout));
            let check = removal_attempt(app, &fixture.repo_id, &linked, cx);
            app.archive_worktree(check, cx);
            assert!(app.navigation.archived.contains(&linked));
        });
        start_note(&fixture, &fixture.checkout, &fixture.root, cx).await;
        close(&fixture, cx);
    }

    #[gpui_kit::test]
    async fn missing_primary_needs_current_draft_consent_and_separate_removal(
        cx: &mut TestAppContext,
    ) {
        let fixture = open_git(cx);
        start_note(&fixture, &fixture.checkout, &fixture.root, cx).await;
        fixture.view.update(cx, |app, _| {
            app.close_diff();
            app.navigation.active_checkout = None;
            let primary = &mut app.navigation.repos[0].checkouts[0];
            assert!(primary.is_primary);
            primary.is_missing = true;
        });
        let remove = |cx: &mut TestAppContext| {
            cx.update_window(fixture.handle, |_, window, cx| {
                fixture
                    .view
                    .update(cx, |app, cx| app.remove_repo(&fixture.repo_id, window, cx));
            })
            .unwrap();
            answer_confirmation(fixture.handle, "Remove from panel", cx);
            cx.run_until_parked();
        };
        remove(cx);
        ask_to_discard(&fixture, cx);
        cx.update_window(fixture.handle, |_, window, cx| {
            let draft = fixture
                .view
                .read(cx)
                .review
                .draft_in(&fixture.checkout)
                .unwrap();
            assert_eq!(draft.input.read(cx).value().as_str(), "Still writing");
            draft
                .input
                .clone()
                .update(cx, |input, cx| input.set_value("Later edit", window, cx));
        })
        .unwrap();
        answer_confirmation(fixture.handle, "Discard draft", cx);
        fixture.view.read_with(cx, |app, cx| {
            let draft = app.review.draft_in(&fixture.checkout).unwrap();
            assert_eq!(draft.input.read(cx).value().as_str(), "Later edit");
        });
        ask_to_discard(&fixture, cx);
        answer_confirmation(fixture.handle, "Discard draft", cx);
        fixture.view.read_with(cx, |app, _| {
            assert!(app.review.composer.is_none());
            assert!(app.navigation.checkout(&fixture.checkout).is_some());
        });
        remove(cx);
        fixture.view.read_with(cx, |app, _| {
            assert!(app.navigation.checkout(&fixture.checkout).is_none());
        });
        close(&fixture, cx);
    }
}
#[cfg(target_os = "macos")]
#[path = "workspace_visual_tests.rs"]
mod workspace_visual_tests;

fn confirmation_open(handle: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
    use gpui_kit::component::WindowExt;
    assert!(
        !cx.has_pending_prompt(),
        "confirmations must not use platform prompts"
    );
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let open = window.has_active_dialog(cx);
        assert_eq!(open, window.try_find("dialog").is_some());
        open
    })
    .unwrap()
}

fn answer_confirmation(handle: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let choice = (0..3usize)
            .find(|choice| {
                window
                    .within("dialog")
                    .try_find(("confirmation-choice", *choice))
                    .is_some_and(|button| button.label() == Some(label))
            })
            .expect("the confirmation offers this action");
        window
            .within("dialog")
            .click(("confirmation-choice", choice), cx);
    })
    .unwrap();
}

fn run_git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A real Git repository with one commit, so a worktree can actually be made.
///
/// The worktree dialog's whole subject is Git's answer, and a fixture made of
/// a plain directory would answer nothing: there is no default branch to
/// resolve, no `.worktrees` to write, and no branch to take.
fn git_repository(base: &Path) -> PathBuf {
    let root = base.join("repo");
    std::fs::create_dir(&root).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "--quiet", "--initial-branch=main"]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "first",
    ]);
    root
}

/// The row announces the session name and state in words.
///
/// The state is drawn as a colour on a glyph, and a colour is not something a
/// screen reader reads, so the words beside the name are the ones that carry it.
#[test]
fn a_terminal_row_announces_the_state_it_draws() {
    use crate::sidebar::session_row_label;
    assert_eq!(
        session_row_label("work", "working"),
        "Terminal session: work, working"
    );
    assert_eq!(
        session_row_label("work", "idle"),
        "Terminal session: work, idle"
    );
}

#[test]
fn a_task_name_suggests_a_branch_only_while_the_person_has_not_edited_it() {
    assert_eq!(TerminalWindow::slug_for("Fix login"), "Fix-login");
    assert_eq!(TerminalWindow::slug_for("  a//b  "), "a-b");
    assert_eq!(TerminalWindow::slug_for("..."), "new-task");
    assert_eq!(TerminalWindow::slug_for(".hidden/x"), "hidden-x");
}

#[gpui_kit::test]
fn the_sidebar_bundles_truetype_faces_and_shapes_fitted_labels(cx: &mut TestAppContext) {
    for bytes in [
        include_bytes!("../assets/fonts/FiraCode-Regular.ttf").as_slice(),
        include_bytes!("../assets/fonts/FiraCode-Bold.ttf").as_slice(),
    ] {
        assert_eq!(&bytes[..4], b"\x00\x01\x00\x00", "expected a TrueType face");
    }

    // The measurement the repo path's fit runs on, in the family the sidebar
    // draws with: shaped, not a character count, and growing with the size.
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(sidebar_text_width(window, "MMMM", 11.) > sidebar_text_width(window, "MM", 11.));
        let root = "/home/person/workspace/deeply/nested/checkout";
        assert!(sidebar_text_width(window, root, 11.) > sidebar_text_width(window, root, 10.));
        assert_eq!(
            sidebar_repo_path(window, root, "checkout", 500., false),
            root
        );
        let branch = "feature/sidebar/weigh-a-label";
        assert_eq!(sidebar_name(window, branch, 1000.), branch);
        let tail = "…/weigh-a-label";
        assert_eq!(
            sidebar_name(
                window,
                branch,
                sidebar_text_width(window, tail, 13.).as_f32()
            ),
            tail
        );
        assert_eq!(sidebar_name(window, branch, 0.), tail);
        assert_eq!(sidebar_name(window, "shell", 0.), "shell");
        assert_eq!(
            sidebar_name(window, "feature//unicode/日本語", 0.),
            "…/日本語"
        );
        let elided = sidebar_repo_path(window, root, "checkout", 200., false);
        assert!(
            elided.starts_with('…') && elided.len() < root.len(),
            "a path wider than the panel kept every segment: {elided}"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[test]
fn sidebar_drag_scroll_speed_grows_toward_the_edge_and_is_bounded() {
    assert_eq!(sidebar_scroll_step(1.), 2.);
    assert_eq!(sidebar_scroll_step(12.), 6.);
    assert_eq!(sidebar_scroll_step(36.), 14.);
    assert_eq!(sidebar_scroll_step(-1.), -2.);
    assert_eq!(sidebar_scroll_step(-36.), -14.);
}

#[gpui_kit::test]
fn rename_limits_typed_names_and_preserves_unicode(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.double_click(format!("select-session-{id}"), cx);
        window.render_frame(cx);
        assert!(window.try_find(format!("select-session-{id}")).is_none());
        window.click(format!("rename-session-{id}"), cx);
        assert!(fixture
            .view
            .read_with(cx, |app, _| app.interaction.editing.is_some()));
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input(&"a".repeat(61), cx);
        fixture.view.read_with(cx, |app, cx| {
            assert_eq!(
                app.interaction
                    .editing
                    .as_ref()
                    .unwrap()
                    .input
                    .read(cx)
                    .value()
                    .as_ref(),
                "a".repeat(60)
            );
        });
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input(&"é".repeat(60), cx);
        window.press("enter", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.navigation.session(&id).unwrap().name, "é".repeat(60));
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn keyboard_focus_on_a_session_reveals_its_sibling_close_button(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = &fixture.sessions[0];
    cx.update_window(fixture.handle, |_, window, cx| {
        pointer_move(window, gpui_kit::point(px(600.), px(400.)), None, cx);
        window.blur(cx);
        window.focus_next(cx);
        window.render_frame(cx);
        for _ in 0..20 {
            window.press("tab", cx);
            if window.find(format!("select-session-{id}")).focused() == Some(true) {
                window.render_frame(cx);
                assert!(window.find(format!("close-session-{id}")).visible());
                return;
            }
        }
        panic!("the terminal row was not reachable in the tab order");
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn repo_menu_trigger_stays_visible_until_escape_dismisses_its_menu(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        let actions = format!("actions-{}", fixture.repo_id);
        window.hover(format!("fold-repo-{}", fixture.repo_id), cx);
        window.click(actions.clone(), cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.interaction.open_repo_menu.as_deref(),
                Some(fixture.repo_id.as_str())
            );
            assert!(!app.navigation.folded_repos.contains(&fixture.repo_id));
        });
        pointer_move(window, gpui_kit::point(px(800.), px(500.)), None, cx);
        window.render_frame(cx);
        assert!(window.find(actions).visible());
        window.press("escape", cx);
    })
    .unwrap();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.interaction.open_repo_menu.is_none()));
    close(&fixture, cx);
}

#[gpui_kit::test]
fn repo_fold_target_covers_the_heading_height(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for click_top_edge in [true, false] {
        let was_folded = fixture.view.read_with(cx, |app, _| {
            app.navigation.folded_repos.contains(&fixture.repo_id)
        });
        cx.update_window(fixture.handle, |_, window, cx| {
            let fold = window
                .find(format!("fold-repo-{}", fixture.repo_id))
                .bounds();
            assert!(
                fold.size.height >= px(26.),
                "fold hitbox spans the heading: {fold:?}"
            );
            let y = if click_top_edge {
                fold.top() + px(1.)
            } else {
                fold.bottom() - px(1.)
            };
            let position = gpui_kit::point(fold.left() + px(12.), y);
            pointer_move(window, position, None, cx);
            pointer_down(window, position, cx);
            pointer_up(window, position, cx);
            window.render_frame(cx);
        })
        .unwrap();
        let is_folded = fixture.view.read_with(cx, |app, _| {
            app.navigation.folded_repos.contains(&fixture.repo_id)
        });
        assert_ne!(
            is_folded,
            was_folded,
            "clicking the {} edge should toggle the repository",
            if click_top_edge { "top" } else { "bottom" }
        );
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
fn only_unselected_workdirs_without_terminals_are_quiet(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.read_with(cx, |app, _| {
        let mut repo = app.navigation.repos[0].clone();
        let checkout = &mut repo.checkouts[0];
        checkout.id.push_str("-other");
        assert!(!app.quiet_workdir(&repo));
        repo.checkouts[0].sessions.clear();
        assert!(app.quiet_workdir(&repo));
        repo.checkouts[0].id = fixture.checkout.clone();
        assert!(!app.quiet_workdir(&repo));
    });
}

#[gpui_kit::test]
fn expanded_worktrees_without_terminals_are_quiet(cx: &mut TestAppContext) {
    let fixture = open_git_with(cx, |nav| {
        nav.active_checkout = None;
        nav.folded_repos.clear();
        nav.folded_checkouts.clear();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        let repo = &app.navigation.repos[0];
        assert!(app.quiet_workdir(repo));
        for checkout in &repo.checkouts {
            window.find(format!("checkout-name-{}", checkout.id));
            assert!(app.quiet_checkout(checkout));
        }
    })
    .unwrap();
}

/// The repository heading starts at the left edge, with the path beside its name.
#[gpui_kit::test]
fn the_repository_heading_left_aligns_its_name_and_path(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let repo = fixture
        .view
        .read_with(cx, |app, _| app.navigation.repos[0].id.clone());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let content = window.find(format!("heading-content-{repo}")).bounds();
        let name = window.find(format!("repo-name-{repo}")).bounds();
        let path = window.find(format!("repo-path-{repo}")).bounds();
        let folder = window
            .find(format!("checkout-glyph-{}", fixture.checkout))
            .bounds();
        let disclosure = window
            .find(format!("fold-checkout-{}", fixture.checkout))
            .bounds();
        assert!(disclosure.right() <= folder.left() && folder.right() <= content.left());
        assert_eq!(
            window
                .find(format!("fold-repo-{repo}"))
                .bounds()
                .size
                .height,
            px(30.)
        );
        assert!(
            path.size.width > px(0.),
            "the fixture's repository has no path"
        );
        assert!(
            (name.left() - content.left()).as_f32().abs() <= 1.,
            "the name must start at the heading's left edge: {name:?} {content:?}"
        );
        assert!(
            (path.left() - name.right() - px(8.)).as_f32().abs() <= 1.,
            "the path must follow the name on the same row: {name:?} {path:?}"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// The heading's name and path are one line of text, and one line of text has
/// one baseline.
///
/// The path is drawn smaller than the name, and a smaller text's baseline sits
/// nearer the foot of its own box: aligning the two boxes at the foot would
/// leave the path hanging below the name. The path is lifted by the
/// difference, so the two share the name's baseline.
#[gpui_kit::test]
fn the_repository_heading_shares_one_baseline(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let repo = fixture
        .view
        .read_with(cx, |app, _| app.navigation.repos[0].id.clone());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let name = window.find(format!("repo-name-{repo}")).bounds();
        let path = window.find(format!("repo-path-{repo}")).bounds();
        let name_baseline = name.bottom()
            - px(baseline_from_bottom(
                window,
                HEADING_NAME_SIZE,
                gpui_kit::FontWeight::SEMIBOLD,
            ));
        let path_baseline = path.bottom()
            - px(baseline_from_bottom(
                window,
                HEADING_PATH_SIZE,
                gpui_kit::FontWeight::NORMAL,
            ));
        let gap = (name_baseline - path_baseline).as_f32();
        assert!(
            gap.abs() <= 0.25,
            "the path hangs {gap}px below the name's baseline"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// A worktree's name is one line, whatever the row has to make room for.
///
/// The pointer on the row gives the room to the figures and to the close
/// button, so a name that fitted a moment ago no longer does. It is cut with
/// an ellipsis; it never takes a second line, which would spill out of the
/// row and over the one below it.
#[gpui_kit::test]
fn a_worktree_name_that_does_not_fit_stays_on_one_line(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let repo = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .find(|repo| repo.id == fixture.repo_id)
            .unwrap()
            .clone()
    });
    let opened =
        navigation::create_worktree(&repo, "native-terminal", "feat/native-terminal", "").unwrap();
    let worktree = opened.checkout_id.clone();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    fixture.view.update(cx, |app, cx| {
        app.navigation.sidebar_width = 240.;
        app.files_panel.diff_totals.insert(
            worktree.clone(),
            DiffTotals {
                additions: 7674,
                deletions: 265,
            },
        );
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let row = window.find(format!("select-checkout-{worktree}")).bounds();
        pointer_move(window, row.center(), None, cx);
        window.render_frame(cx);
        let name = window.find(format!("checkout-name-{worktree}")).bounds();
        assert!(
            name.size.height <= px(22.),
            "the name took a second line: {name:?}"
        );
        assert!(
            name.right() <= row.right(),
            "the name runs out of the row: {name:?} {row:?}"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A row that says a terminal is starting keeps its words inside the panel.
///
/// The row is as wide as the panel and the sentence is longer than the room
/// left of it, so the sentence is cut with an ellipsis rather than running
/// under the panel's edge.
#[gpui_kit::test]
fn a_pending_terminal_row_stays_inside_the_panel(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, cx| {
        app.navigation.repos[0].name =
            "a-directory-name-longer-than-the-panel-it-is-drawn-in".into();
        app.navigation
            .pending
            .insert("pending-1".into(), fixture.checkout.clone());
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let panel = window.find("navigation-panel").bounds();
        let text = window
            .find(format!("pending-{}", fixture.checkout))
            .bounds();
        assert!(
            text.right() <= panel.right(),
            "the row runs out of the panel: {text:?} {panel:?}"
        );
        assert!(
            text.size.height <= px(22.),
            "the sentence took a second line: {text:?}"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn protected_checkouts_have_no_lifecycle_controls(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let home = "checkout:home-worktree";
    fixture.view.update(cx, |app, cx| {
        let repo = &mut app.navigation.repos[0];
        repo.kind = RepoKind::Git;
        repo.checkouts[0].is_missing = true;
        let mut checkout = repo.checkouts[0].clone();
        checkout.id = home.into();
        checkout.is_primary = false;
        checkout.is_missing = false;
        checkout.sessions.clear();
        repo.checkouts.push(checkout);
        app.navigation.home = Some(home.into());
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(format!("dismiss-missing-{}", fixture.checkout))
            .is_none());
        assert!(window
            .try_find(format!("worktree-actions-{home}"))
            .is_none());
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// Theming a row must not move it, nor take its controls with it.
///
/// The row's own geometry and the position of the control that acts on it are
/// the hitbox contract the drag gesture and the keyboard order both rely on.
/// A wash that changes the row's padding, or a font that changes its measure,
/// breaks both silently, so this is asserted against the drawn frame rather
/// than against the style that produced it.
#[gpui_kit::test]
fn the_pointer_states_do_not_move_a_row_or_its_controls(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let open_row = format!("select-session-{}", fixture.sessions[0]);
    let other_row = format!("select-session-{}", fixture.sessions[1]);
    let close = format!("close-session-{}", fixture.sessions[0]);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        pointer_move(window, gpui_kit::point(px(800.), px(500.)), None, cx);
        let (rest_row, rest_close) = (
            window.find(open_row.clone()).bounds(),
            window.find(close.clone()).bounds(),
        );
        for row in [&open_row, &other_row] {
            window.hover(row.clone(), cx);
            window.render_frame(cx);
            assert_eq!(
                window.find(open_row.clone()).bounds(),
                rest_row,
                "hovering {row} moved a row"
            );
            assert_eq!(
                window.find(close.clone()).bounds(),
                rest_close,
                "hovering {row} moved its close control"
            );
            assert!(
                window.find(open_row.clone()).visible(),
                "hovering {row} took the open row off the panel"
            );
        }
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// The open row stays the open row while the pointer is on it.
///
/// Selection is announced and is what the keyboard order follows, so the one
/// thing a pointer must not do is talk the window out of it.
#[gpui_kit::test]
fn the_open_row_stays_selected_while_the_pointer_is_on_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let open_row = format!("select-session-{}", fixture.sessions[0]);
    let other_row = format!("select-session-{}", fixture.sessions[1]);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(open_row.clone(), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find(open_row.clone()).selected(),
            Some(true),
            "the row was clicked, so it is the open one"
        );
        for row in [&open_row, &other_row] {
            window.hover(row.clone(), cx);
            window.render_frame(cx);
            assert_eq!(
                window.find(open_row.clone()).selected(),
                Some(true),
                "hovering {row} stopped the open row reading as open"
            );
            assert_eq!(
                window.find(other_row.clone()).selected(),
                Some(false),
                "hovering {row} opened the row it is not on"
            );
        }
    })
    .unwrap();
    dispose(&fixture, cx);
}
/// Reading a file is not unfinished work, so clicking through files adds no
/// row of unfinished work — and a file somebody types in is, without being
/// asked for.
#[gpui_kit::test]
async fn only_the_files_being_edited_are_unfinished_work_rows(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    for path in ["one.txt", "two.txt", "three.txt"] {
        std::fs::write(fixture.root.join(path), "one line\n").unwrap();
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&checkout).unwrap().clone();
                app.request_document(repo, checkout, path.into(), window, cx);
            });
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
            fixture
                .view
                .read(cx)
                .document_pane
                .open_document
                .as_ref()
                .is_some_and(|(id, preview)| id == &checkout && preview.path() == path)
        })
        .await;
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("item-row-three.txt (edited)").is_none(),
            "three files read and none of them typed in is not unfinished work"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A draft is a row from the first keystroke, and it stops being one when the
/// draft is settled — saved, discarded, or undone back to what the file holds.
#[gpui_kit::test]
async fn a_row_is_a_draft_and_not_a_file_you_are_reading(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    std::fs::write(fixture.root.join("code.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&checkout).unwrap().clone();
            app.request_document(repo, checkout, "code.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("item-row-0").is_none(),
            "an open file nobody has typed in is being read, which is not a row"
        );
        let editor = fixture.view.read_with(cx, |app, _| {
            app.document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state
                .clone()
        });
        window.click(("input", editor.entity_id()), cx);
        window.input(" typed", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("select-item-code.rs (edited)").label(),
            Some("unsaved edits in main: code.rs (edited)"),
            "a draft is what the person is in the middle of, and the row says so"
        );
        assert_eq!(
            window.find("select-item-code.rs (edited)").selected(),
            Some(true),
            "the draft is what the pane is showing"
        );
        window.press("esc", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("item-row-0").is_none(),
            "discarding the draft is what settles it, and the row goes with it"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A note is a row from the moment it is written, it says how many, and it goes
/// when the review that holds it has nothing left in it.
#[gpui_kit::test]
fn a_note_is_a_row_that_says_how_many(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    let note = |id: &str, path: &str, outdated: bool| muster_core::review::ReviewNote {
        id: id.into(),
        checkout_id: checkout.clone(),
        path: path.into(),
        side: muster_core::review::ReviewSide::New,
        line_start: 1,
        line_end: None,
        content: "look at this".into(),
        code: "a line".into(),
        code_hash: muster_core::review::review_anchor_hash("a line"),
        outdated,
    };
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&checkout, None, cx);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("item-row-0").is_none(),
            "a change set nobody has written a note on is not unfinished work"
        );
    })
    .unwrap();
    fixture.view.update(cx, |app, _| {
        app.review
            .notes
            .insert(checkout.clone(), vec![note("one", "notes.txt", false)]);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("select-item-notes.txt (note)").label(),
            Some("review notes in main: notes.txt (note)"),
            "a note is work the pane is not showing, and the row names it"
        );
    })
    .unwrap();
    fixture.view.update(cx, |app, _| {
        app.review.notes.insert(
            checkout.clone(),
            vec![
                note("one", "notes.txt", false),
                note("two", "notes.txt", false),
                note("three", "other.txt", false),
            ],
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("select-item-notes.txt (2 notes)").label(),
            Some("review notes in main: notes.txt (2 notes)"),
            "a row that said one note when there were two would be a claim nobody made"
        );
        assert!(
            window.find("select-item-other.txt (note)").visible(),
            "each file a review has notes on is a row of its own"
        );
        for label in ["notes.txt (2 notes)", "other.txt (note)"] {
            assert!(window.find(format!("item-review-icon-{label}")).visible());
        }
    })
    .unwrap();
    // An outdated note is one the person has said is not part of this review, so
    // it is not one the row counts — the same rule the diff's own count uses, or
    // the panel and the pane would disagree about how many notes there are.
    fixture.view.update(cx, |app, _| {
        app.review.notes.insert(
            checkout.clone(),
            vec![
                note("one", "notes.txt", true),
                note("two", "notes.txt", true),
            ],
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("item-row-notes.txt (2 notes)").is_none());
        assert!(
            window
                .try_find("item-review-icon-notes.txt (2 notes)")
                .is_none(),
            "a file with only excluded notes no longer shows the icon"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// Clicking a review in another worktree switches the pane to that worktree.
///
/// The terminal row already answered which checkout the pane was on. The review
/// row has to answer the same question before opening its diff; otherwise the
/// diff belongs to one checkout while the pane still renders the other one's
/// terminal.
#[gpui_kit::test]
async fn clicking_a_review_item_switches_to_its_worktree(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (worktree, path) = add_worktree(&fixture, cx);
    std::fs::write(path.join("notes.txt"), "review this\n".repeat(500)).unwrap();
    let note = muster_core::review::ReviewNote {
        id: "review-note".into(),
        checkout_id: worktree.clone(),
        path: "notes.txt".into(),
        side: muster_core::review::ReviewSide::New,
        line_start: 350,
        line_end: None,
        content: "look at this".into(),
        code: "review this".into(),
        code_hash: muster_core::review::review_anchor_hash("review this"),
        outdated: false,
    };
    fixture.view.update(cx, |app, cx| {
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(fixture.checkout.as_str())
        );
        app.review.notes.insert(worktree.clone(), vec![note]);
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let item = "select-item-notes.txt (note)";
        assert!(window.find(item).visible(), "the review row is on screen");
        window.click(item, cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(worktree.as_str()),
            "the review's checkout becomes active"
        );
        assert_eq!(
            app.diff_pane.open_diff,
            Some((worktree.clone(), Some("notes.txt".into()))),
            "the clicked file becomes the active diff"
        );
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .is_some_and(|view| view.ready.contains("notes.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.find("review-card-review-note").visible());
        assert!(
            window.find("select-view-diff:notes.txt").bounds().top()
                < window.find("select-item-notes.txt (note)").bounds().top()
        );
        window.press("home", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("review-card-review-note").is_none());
        window.click("item-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("crumb-menu-row-1", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.find("review-card-review-note").visible());
        assert_eq!(
            window.find("select-item-notes.txt (note)").selected(),
            Some(true)
        );
        fixture.view.update(cx, |app, cx| {
            app.switch_sidebar_view(true);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("select-item-notes.txt (note)").is_none());
        assert_eq!(
            window.find("select-view-diff:notes.txt").selected(),
            Some(true)
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A file on screen is a row of its own, and the terminal it replaced is not
/// marked.
///
/// A terminal left marked while a file is being read says the pane is
/// somewhere else, and it is the one thing in the panel that is plainly wrong.
#[gpui_kit::test]
async fn a_file_on_screen_is_a_row_and_the_terminal_is_not(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let session = fixture.sessions[1].clone();
    std::fs::write(fixture.directory.path().join("code.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "code.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let view = window.find("select-view-code.rs");
        let label = view.label().unwrap();
        assert!(
            label.starts_with("Preview of code.rs in "),
            "the row says what the pane is on, and what it is: {label}"
        );
        assert_eq!(
            window.find("select-view-code.rs").selected(),
            Some(true),
            "the row that names the file on screen is the row that is open"
        );
        assert_eq!(
            window.find(format!("select-session-{session}")).selected(),
            Some(false),
            "a terminal left marked while a file is read says the pane is somewhere else"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn focus_terminal_shortcut_does_not_focus_a_hidden_shell(cx: &mut TestAppContext) {
    let fixture = open(cx);
    std::fs::write(fixture.directory.path().join("active.txt"), "base").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_document(repo, checkout, "active.txt".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        let editor = app
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .focus_handle(cx);
        let terminal = app.terminal().unwrap().read(cx).focus_handle(cx);
        assert!(editor.is_focused(window));
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-escape"
            } else {
                "ctrl-shift-escape"
            },
            cx,
        );
        assert!(!terminal.is_focused(window));
        assert!(editor.is_focused(window));
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// Opening different files keeps independent slots; selecting one must not reorder them.
#[gpui_kit::test]
async fn reading_through_files_preserves_their_opening_order(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    for path in ["one.txt", "two.txt", "three.txt"] {
        std::fs::write(fixture.root.join(path), "one line\n").unwrap();
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&checkout).unwrap().clone();
                app.request_document(repo, checkout, path.into(), window, cx);
            });
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
            fixture
                .view
                .read(cx)
                .document_pane
                .open_document
                .as_ref()
                .is_some_and(|(id, preview)| id == &checkout && preview.path() == path)
        })
        .await;
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let one = window.find("select-view-one.txt");
        let two = window.find("select-view-two.txt");
        let three = window.find("select-view-three.txt");
        assert!(
            one.bounds().top() < two.bounds().top() && two.bounds().top() < three.bounds().top()
        );
        assert_eq!(one.selected(), Some(false));
        assert_eq!(three.selected(), Some(true));
        assert_eq!(
            window.find("select-view-three.txt").label(),
            Some("Preview of three.txt in main"),
            "the row says what the pane is on"
        );
        assert!(
            window.try_find("item-row-three.txt (edited)").is_none(),
            "a file somebody only read is not unfinished work"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The row outlives the terminal that replaced it.
///
/// A click on a terminal is a navigation and not a close, so the file that was
/// open is still one click away: the row is the way back to it.
#[gpui_kit::test]
async fn the_view_row_outlives_the_terminal_that_replaced_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let session = fixture.sessions[1].clone();
    std::fs::write(fixture.directory.path().join("code.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "code.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-session-{session}"), cx);
        window.render_frame(cx);
        assert!(
            window.try_find("select-view-code.rs").is_some(),
            "the row is the way back to the file that was open"
        );
        assert_eq!(
            window.find("select-view-code.rs").selected(),
            Some(false),
            "the pane is on the terminal now, so the row is not the open one"
        );
        assert_eq!(
            window.find(format!("select-session-{session}")).selected(),
            Some(true),
            "the terminal is what the pane is showing"
        );
        window.click("select-view-code.rs", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("select-view-code.rs").selected(),
            Some(true),
            "the row is the way back, and it brought the file with it"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// The row closes what it names.
///
/// A close is a close: the view goes and the row goes with it, and the pane
/// is back on the terminal it came from.
#[gpui_kit::test]
async fn the_view_row_closes_what_it_names(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let session = fixture.sessions[1].clone();
    std::fs::write(fixture.directory.path().join("code.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "code.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover("select-view-code.rs", cx);
        window.click("close-view-code.rs", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("select-view-code.rs").is_none(),
            "a close is a close: the row goes with the view it named"
        );
        assert_eq!(
            window.find(format!("select-session-{session}")).selected(),
            Some(true),
            "the pane is back on the terminal"
        );
    })
    .unwrap();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.document_pane.open_document.is_none()));
    dispose(&fixture, cx);
}

/// A change set is a diff, and it says so.
///
/// The change set is not a terminal either, and the row that says which it is
/// is the one that wears the selection.
#[gpui_kit::test]
fn a_change_set_is_a_diff_row(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = fixture.checkout.clone();
    std::fs::write(fixture.root.join("change.txt"), "first\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&checkout, None, cx);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("select-view-changes").label(),
            Some("Diff of the changes in main"),
            "a change set is a diff, and the row says so"
        );
        assert_eq!(
            window.find("select-view-changes").selected(),
            Some(true),
            "the row that names what is on screen is the row that is open"
        );
        assert_eq!(
            window
                .find(format!("select-checkout-{checkout}"))
                .selected(),
            Some(false),
            "the workdir row gives the selection up to what is inside it"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn terminal_marker_inverts_the_drop_slot_and_rejects_stale_positions(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, _| {
        let mut checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
        let mut third = checkout.sessions[0].clone();
        third.id = "third".into();
        checkout.sessions.push(third);
        let mut drag = SidebarDrag {
            kind: SidebarDragKind::Terminal {
                session_id: checkout.sessions[1].id.clone(),
                source_checkout: checkout.id.clone(),
            },
            origin: (0., 0.),
            position: (0., 0.),
            started: true,
            target: None,
        };
        for (index, expected) in [(0, Some((0, 0))), (1, None), (2, Some((3, 2))), (3, None)] {
            drag.target = Some(SidebarDropTarget::Terminal {
                checkout_id: checkout.id.clone(),
                index,
                edge: DropEdge::BeforeNext,
            });
            assert_eq!(
                drag.terminal_marker(&app.navigation, &checkout, drag.target.as_ref().unwrap())
                    .map(|(row, index, _)| (row, index)),
                expected
            );
        }
        drag.target = Some(SidebarDropTarget::Terminal {
            checkout_id: checkout.id.clone(),
            index: 0,
            edge: DropEdge::BeforeNext,
        });
        drag.started = false;
        assert!(drag
            .terminal_marker(&app.navigation, &checkout, drag.target.as_ref().unwrap())
            .is_none());
        drag.started = true;
        checkout.sessions.remove(1);
        assert!(drag
            .terminal_marker(&app.navigation, &checkout, drag.target.as_ref().unwrap())
            .is_none());
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn insertion_row_does_not_change_a_stationary_drag_target(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let first = &fixture.sessions[0];
    let dragged = &fixture.sessions[1];
    cx.update_window(fixture.handle, |_, window, cx| {
        let from = window
            .find(format!("select-session-{dragged}"))
            .bounds()
            .center();
        let first_bounds = window.find(format!("select-session-{first}")).bounds();
        let to = gpui_kit::point(first_bounds.center().x, first_bounds.top() + px(3.));
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        for _ in 0..3 {
            pointer_move(window, to, Some(MouseButton::Left), cx);
            window.render_frame(cx);
            assert!(
                window
                    .find(format!("select-session-{first}"))
                    .bounds()
                    .top()
                    > to.y,
                "the insertion row must occupy the space above the first session"
            );
            fixture.view.read_with(cx, |app, _| {
                assert_eq!(
                    app.interaction
                        .sidebar_drag
                        .as_ref()
                        .unwrap()
                        .target
                        .as_ref()
                        .and_then(|target| match target {
                            SidebarDropTarget::Terminal { index, .. } => Some(*index),
                            SidebarDropTarget::Workdir { .. } => None,
                        }),
                    Some(0)
                );
            });
        }
        pointer_up(window, to, cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.checkout(&fixture.checkout).unwrap().sessions[0].id,
            *dragged
        );
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn a_count_sweep_answers_every_batch_and_never_turns_a_failure_into_zero(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let root = git_repository(directory.path());
    let opened = navigation::open_directory(&root).unwrap();
    std::fs::write(root.join("untracked"), "one\ntwo\n").unwrap();
    let checkout = opened.repo.checkouts[0].clone();
    let mut invalid = checkout.clone();
    invalid.is_missing = true;
    let repo = Arc::new(opened.repo);
    let mut work = vec![("invalid".into(), repo.clone(), invalid)];
    for index in 0..SWEEP_CONCURRENCY + 1 {
        work.push((index.to_string(), repo.clone(), checkout.clone()));
    }
    let executor = cx.update(|cx| cx.background_executor().clone());
    executor.allow_parking();
    let results = count_sweep(work, navigation::DiffOrigin::DefaultBranch, executor).await;
    assert_eq!(results.len(), SWEEP_CONCURRENCY + 2);
    assert!(results[0].2.is_err());
    for (index, (_, path, total)) in results.into_iter().skip(1).enumerate() {
        assert_eq!(path, checkout.path);
        assert_eq!(
            total.unwrap(),
            DiffTotals {
                additions: 2,
                deletions: 0
            },
            "{index}"
        );
    }
}

#[gpui_kit::test]
fn focused_counts_keep_other_rows_and_only_read_the_active_checkout_and_diff(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| {
        let checkouts = &mut app.navigation.repos[0].checkouts;
        for id in ["other", "diff"] {
            let mut checkout = checkouts[0].clone();
            checkout.id = id.into();
            checkouts.push(checkout);
        }
        let ids = |app: &TerminalWindow, scope| {
            let diff = app.diff_pane.open_diff.as_ref().map(|(id, _)| id.as_str());
            let work = FilesPanel::diff_checkout_work(&app.navigation, diff, scope);
            assert!(work
                .iter()
                .all(|(_, repo, _)| Arc::ptr_eq(repo, &work[0].1)));
            work.into_iter().map(|(id, ..)| id).collect::<Vec<_>>()
        };
        let active = fixture.checkout.as_str();
        app.diff_pane.open_diff = Some((fixture.checkout.clone(), None));
        assert_eq!(ids(app, CountScope::Focused), [active]);
        app.diff_pane.open_diff = Some(("diff".into(), None));
        assert_eq!(ids(app, CountScope::Focused), [active, "diff"]);
        assert_eq!(ids(app, CountScope::All), [active, "other", "diff"]);
        app.navigation.archived.insert("diff".into());
        assert_eq!(ids(app, CountScope::Focused), [active]);
        app.files_panel
            .diff_totals
            .insert("other".into(), DiffTotals::default());
        app.count_diff_totals(CountScope::Focused, cx);
        assert!(app.files_panel.diff_totals.contains_key("other"));
    });
}

#[gpui_kit::test]
async fn diff_refresh_is_immediate_coalesced_and_skips_plain_folders(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let plain = tempfile::tempdir().unwrap();
    let opened = navigation::open_directory(plain.path()).unwrap();
    let plain_id = opened.checkout_id.clone();
    let path = fixture.root.join("new-file");
    std::fs::write(&path, "one\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.merge(opened, false);
        app.refresh_diff_totals(cx);
        assert!(app.files_panel.diff_refresh_running);
        app.refresh_diff_totals(cx);
        assert!(app.files_panel.diff_refresh_again);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        let app = fixture.view.read(cx);
        !app.files_panel.diff_refresh_running
            && app
                .files_panel
                .diff_totals
                .get(&fixture.checkout)
                .is_some_and(|counts| counts.additions == 1)
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.files_panel.diff_refresh_again);
        assert!(!app.files_panel.diff_totals.contains_key(&plain_id));
    });
    std::fs::write(&path, "one\ntwo\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .get(&fixture.checkout)
            .is_some_and(|counts| counts.additions == 2)
    })
    .await;
    close(&fixture, cx);
}

#[gpui_kit::test]
fn a_file_count_yields_to_line_totals_without_moving_the_branch(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let id = fixture.checkout.clone();
    fixture.view.update(cx, |app, cx| {
        app.files_panel
            .git_status
            .insert(id.clone(), status_of(&[("a.rs", "M"), ("b.rs", "A")]));
        app.files_panel.diff_totals.insert(
            id.clone(),
            DiffTotals {
                additions: 15,
                deletions: 3,
            },
        );
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let count = format!("change-count-{id}");
        let branch = format!("checkout-name-{id}");
        let name = window.find(branch.clone()).bounds();
        assert!(window.find(count.clone()).bounds().size.width > px(0.));
        pointer_move(window, name.center(), None, cx);
        window.render_frame(cx);
        assert_eq!(window.find(branch).bounds().origin, name.origin);
        assert_eq!(window.find(count.clone()).bounds().size.width, px(0.));
        assert!(
            window
                .find(format!("diff-figures-{id}"))
                .bounds()
                .size
                .width
                > px(0.)
        );
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .git_status_errors
                .insert(id.clone(), "unavailable".into());
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(count).is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn hovering_a_checkout_opens_its_line_counts(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("changed"), "one\ntwo\n").unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.refresh_diff_totals(cx));
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .get(&fixture.checkout)
            .is_some_and(|counts| counts.additions == 2)
    })
    .await;

    let width = |cx: &mut TestAppContext, id: &str| {
        let mut found = None;
        cx.update_window(fixture.handle, |_, window, _| {
            found = window
                .try_find(SharedString::from(id.to_owned()))
                .map(|snapshot| snapshot.bounds().size.width.as_f32());
        })
        .unwrap();
        found
    };

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    // At rest the addition mark remains visible even if status arrived first.
    assert_eq!(
        width(cx, &format!("diff-figures-{}", fixture.checkout)),
        Some(0.),
        "the figures were open before the pointer arrived"
    );
    assert!(width(cx, &format!("diff-mark-add-{}", fixture.checkout)).unwrap_or(0.) > 0.);

    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(format!("select-checkout-{}", fixture.checkout), cx);
        window.render_frame(cx);
    })
    .unwrap();
    let figures = width(cx, &format!("diff-figures-{}", fixture.checkout)).unwrap();
    assert!(figures > 0., "hover left the line counts closed: {figures}");
    assert_eq!(
        width(cx, &format!("diff-mark-add-{}", fixture.checkout)),
        Some(0.),
        "the mark did not give way to the figures"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn the_pointer_over_a_row_reveals_its_own_controls(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (worktree, _) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();

    // The real pointer, not an element flag: hover has to survive hit-testing
    // through the overlays the row draws on top of itself.
    let cross = format!("worktree-actions-{worktree}");
    cx.update_window(fixture.handle, |_, window, cx| {
        let row = window.find(format!("select-checkout-{worktree}")).bounds();
        pointer_move(window, row.center(), None, cx);
        window.render_frame(cx);
        assert!(
            window.find(cross.clone()).visible(),
            "the row's own action stayed hidden under the pointer"
        );
    })
    .unwrap();

    // Moving away takes the affordance back, so the panel is not left lit.
    cx.update_window(fixture.handle, |_, window, cx| {
        pointer_move(window, gpui_kit::point(px(900.), px(600.)), None, cx);
        window.render_frame(cx);
        assert!(!window.find(cross).visible());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn the_background_sweep_finds_counts_with_only_the_pointer_over_a_row(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| app.start_maintenance(cx));
    std::fs::write(fixture.root.join("changed"), "one\ntwo\n").unwrap();

    // Nothing asks for these counts: the sweep does, the way it does in the app.
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .get(&fixture.checkout)
            .is_some_and(|counts| counts.additions == 2)
    })
    .await;

    let figures = format!("diff-figures-{}", fixture.checkout);
    let mark = format!("diff-mark-add-{}", fixture.checkout);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        pointer_move(
            window,
            window
                .find(format!("select-checkout-{}", fixture.checkout))
                .bounds()
                .center(),
            None,
            cx,
        );
        window.render_frame(cx);
        let open = window.find(figures.clone()).bounds().size.width.as_f32();
        assert!(
            open > 0.,
            "the sweep counted the file but hover left the figures closed"
        );
        assert_eq!(window.find(mark).bounds().size.width.as_f32(), 0.);
    })
    .unwrap();
    close(&fixture, cx);
}

/// A worktree Git made outside the app belongs to the panel.
///
/// The agent that made it did not ask this app for anything: Git knows the
/// worktree, and the panel's own refresh is what tells the person about it.
#[gpui_kit::test]
async fn a_worktree_git_made_outside_the_app_appears_in_the_panel(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| app.start_maintenance(cx));

    // Git makes the worktree, not the app: what an agent does from its own shell.
    let path = fixture.root.parent().unwrap().join("agent-task");
    run_git(
        &fixture.root,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature/agent",
            path.to_str().unwrap(),
        ],
    );

    // Nothing asks for this checkout: the refresh does, the way it does in
    // the app.
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        fixture.view.read(cx).navigation.repos[0].checkouts.len() == 2
    })
    .await;

    let branch = fixture.view.read_with(cx, |app, _| {
        app.navigation.repos[0].checkouts[1].branch.clone()
    });
    assert_eq!(branch.as_deref(), Some("feature/agent"));
    let id = fixture
        .view
        .read_with(cx, |app, _| app.navigation.repos[0].checkouts[1].id.clone());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(format!("select-checkout-{id}")).is_some(),
            "the worktree Git made is in the model but has no row in the panel"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A folder that became a repository is a workdir with worktrees.
///
/// An agent that sets a project up leaves a plain folder holding a repository
/// and the worktrees it made. The panel called the folder plain when it was
/// given, and nothing may keep it there: the worktrees belong to the panel.
#[gpui_kit::test]
async fn a_plain_workdir_that_became_a_repository_gains_its_worktrees(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("later");
    std::fs::create_dir(&root).unwrap();
    let opened = navigation::open_directory(&root).unwrap();
    assert_eq!(opened.repo.kind, RepoKind::Plain);
    let (handle, view) = open_over(opened, cx);

    // The agent makes the folder a repository, and gives it a worktree.
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "--quiet", "--initial-branch=main"]);
    git(&[
        "-c",
        "user.email=muster@example.test",
        "-c",
        "user.name=Muster",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "first",
    ]);
    git(&[
        "worktree",
        "add",
        "--quiet",
        "-b",
        "feature/agent",
        root.join("agent-task").to_str().unwrap(),
    ]);

    view.update(cx, |app, cx| app.start_maintenance(cx));
    cx.wait_for(handle, Duration::from_secs(30), |_, cx| {
        view.read(cx)
            .navigation
            .repos
            .iter()
            .any(|repo| repo.kind == RepoKind::Git && repo.checkouts.len() == 2)
    })
    .await;

    let id = view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .find(|repo| repo.kind == RepoKind::Git)
            .and_then(|repo| repo.checkouts.get(1))
            .map(|checkout| checkout.id.clone())
            .expect("the worktree the agent made")
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(format!("select-checkout-{id}")).is_some(),
            "the worktree the agent made has no row in the panel"
        );
    })
    .unwrap();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    view.update(cx, |app, _| app.terminals_state.owner.stop());
}

#[gpui_kit::test]
async fn hover_opens_counts_wide_enough_to_need_the_strip(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // The shape a real worktree produces: five digits on each side, which is
    // wider than the strip a bare mark reserves and has to open into.
    let (worktree, _) = add_worktree(&fixture, cx);
    fixture.view.update(cx, |app, cx| {
        app.files_panel.diff_totals.insert(
            worktree.clone(),
            DiffTotals {
                additions: 43_084,
                deletions: 354,
            },
        );
        cx.notify();
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window
                .try_find(format!("diff-figures-{worktree}"))
                .map(|snapshot| snapshot.bounds().size.width.as_f32()),
            Some(0.),
            "wide figures were open before the pointer arrived"
        );
        let row = window.find(format!("select-checkout-{worktree}")).bounds();
        pointer_move(window, row.center(), None, cx);
        window.render_frame(cx);
        let open = window
            .find(format!("diff-figures-{worktree}"))
            .bounds()
            .size
            .width
            .as_f32();
        assert!(open > 40., "the figures did not open wide enough: {open}");
        // And the cross keeps its own strip, so the figures never run under it.
        let cross = window.find(format!("worktree-actions-{worktree}")).bounds();
        assert!(
            figures_right_of(window, &worktree) <= cross.left().as_f32() + 0.5,
            "the figures reached into the cross's slot"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

fn figures_right_of(window: &mut Window, checkout: &str) -> f32 {
    window
        .find(format!("diff-figures-{checkout}"))
        .bounds()
        .right()
        .as_f32()
}

#[gpui_kit::test]
fn plain_directory_has_one_heading_and_a_full_width_new_terminal_row(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let id = &fixture.checkout;
        let repo = &fixture.view.read(cx).navigation.repos[0].id;
        let heading = window.find(format!("heading-{repo}")).bounds();
        let action = window.find(format!("new-terminal-{id}")).bounds();
        let name = window.find(format!("repo-name-{repo}")).bounds();
        assert!(window.try_find(format!("checkout-name-{id}")).is_none());
        assert!(heading.contains(&name.center()));
        let label = window.find(format!("new-terminal-label-{id}")).bounds();
        let session = window
            .find(format!("session-name-{}", fixture.sessions[0]))
            .bounds();
        let row = window
            .find(format!("select-session-{}", fixture.sessions[0]))
            .bounds();
        assert!(action.top() >= row.bottom());
        assert!(action.contains(&label.center()));
        assert!((action.right() - row.right()).as_f32().abs() <= 1.);
        assert!((label.left() - session.left()).as_f32().abs() <= 1.);
        assert!(session.left() > name.left());
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn worktree_creation_cannot_submit_while_defaults_are_loading(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx);
            assert!(app.dialogs.worktree.as_ref().unwrap().loading_defaults);
            app.submit_worktree(window, cx);
            assert!(!app.dialogs.worktree.as_ref().unwrap().busy);
        });
        window.render_frame(cx);
        assert!(window.find("worktree-task").visible());
        assert!(window.find("worktree-branch").visible());
        assert!(window.find("worktree-base").visible());
        assert_eq!(window.find("worktree-create").disabled(), Some(true));
        fixture.view.update(cx, |app, cx| {
            let draft = app.dialogs.worktree.as_ref().unwrap();
            let request = draft.request_id;
            draft
                .base
                .update(cx, |input, cx| input.set_value("release", window, cx));
            app.apply_worktree_defaults(
                &fixture.repo_id,
                request,
                Ok(navigation::WorktreeDefaults {
                    location: fixture.root.join(".worktrees"),
                    default_branch: "main".into(),
                    start_ref: "refs/heads/main".into(),
                }),
                window,
                cx,
            );
            let draft = app.dialogs.worktree.as_ref().unwrap();
            assert!(!draft.loading_defaults);
            assert_eq!(draft.base.read(cx).value(), "release");
            close_worktree_dialog(app, cx);
        });
    })
    .unwrap();
    close(&fixture, cx);
}

/// A plain directory with two live terminals, as the sidebar tests open one.
///
/// `pub(super)` because the title bar's own tests draw over the same window
/// rather than standing up a second fixture for it.
pub(super) struct Fixture {
    pub(super) directory: TempDir,
    pub(super) handle: AnyWindowHandle,
    pub(super) view: Entity<TerminalWindow>,
    backend: Arc<TerminalBackend>,
    pub(super) checkout: String,
    pub(super) sessions: Vec<String>,
}

pub(super) fn open(cx: &mut TestAppContext) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let repo = Repo::plain(directory.path(), "test").unwrap();
    let checkout = repo.checkouts[0].id.clone();
    let backend = Arc::new(TerminalBackend::default());
    let sessions: Vec<String> = (0..2)
        .map(|_| {
            format!(
                "sidebar-test-{}-{}",
                std::process::id(),
                NEXT_SESSION.fetch_add(1, Ordering::Relaxed)
            )
        })
        .collect();
    let window_sessions = sessions.clone();
    let session_directory = directory.path().to_owned();
    let window_backend = backend.clone();
    let window_checkout = checkout.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        load_fonts(cx);
        crate::theme::install(cx);
        // A card slides into place when it opens, and a click that lands while
        // it moves is a click on nothing: the tests draw the frame as it is.
        cx.set_reduce_motion(true);
    });
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            window_bounds(WindowGeometry::default(), cx),
            cx,
            move |window, cx| {
                cx.new(|cx| {
                    let mut app = TerminalWindow::empty(window_backend.clone(), true, cx);
                    app.navigation.merge(
                        navigation::OpenedDirectory {
                            repo,
                            checkout_id: window_checkout.clone(),
                        },
                        true,
                    );
                    for id in window_sessions {
                        let mut config = TerminalSessionConfig::new(
                            id.clone(),
                            session_directory.clone(),
                            80,
                            24,
                            Some(PathBuf::from("/bin/sh")),
                        );
                        // Keep a shell parent and enable job control, like the application's
                        // interactive login shell. An exec-optimized `sh -c cat` has
                        // no separate foreground process group to observe.
                        config.args = Some(vec!["-c".into(), "set -m; cat; :".into()]);
                        config.status_interval = Duration::from_millis(20);
                        let shell = app.terminals_state.owner.spawn(config).unwrap();
                        // The child starts once the size it will keep is known: a
                        // terminal that is never on screen is sized here. `start_at`
                        // applies that size and starts the child in one step, so
                        // the size is settled before any view measures its own: a
                        // queued resize would land after the view's size and put
                        // the grid back at the older one.
                        shell
                            .session
                            .start_at(80, 24)
                            .expect("the session takes its size");
                        let terminal = cx.new(|cx| {
                            TerminalView::new(shell.session.clone(), shell.metrics.clone(), cx)
                        });
                        app.terminals_state.terminals.insert(
                            id.clone(),
                            LiveTerminal {
                                checkout_id: window_checkout.clone(),
                                view: terminal,
                                shell,
                            },
                        );
                        app.navigation.add_session(
                            Session {
                                id: id.clone(),
                                checkout_id: window_checkout.clone(),
                                name: "sh".into(),
                                created_at: "test".into(),
                                session_type: SessionType::Shell,
                                status: SavedSessionStatus::Active,
                            },
                            Some(app.navigation.revision),
                        );
                    }
                    app.focus_terminal(window, cx);
                    app
                })
            },
        )
    });
    let (handle, view) = crate::test_window::finish(cx, task).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    Fixture {
        directory,
        handle,
        view,
        backend,
        checkout,
        sessions,
    }
}

pub(super) fn dispose(fixture: &Fixture, cx: &mut TestAppContext) {
    cx.update_window(fixture.handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

pub(super) fn pointer_move(
    window: &mut Window,
    position: Point<Pixels>,
    pressed_button: Option<MouseButton>,
    cx: &mut App,
) {
    window.dispatch_event(
        MouseMoveEvent {
            position,
            pressed_button,
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

pub(super) fn pointer_down(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

pub(super) fn pointer_up(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

fn pointer_exit(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseExitEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

fn drag_pointer(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, cx: &mut App) {
    pointer_move(window, from, None, cx);
    pointer_down(window, from, cx);
    pointer_move(window, to, Some(MouseButton::Left), cx);
    pointer_up(window, to, cx);
}

#[gpui_kit::test]
fn real_sidebar_selection_retains_both_terminal_entities(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let before = fixture.view.read_with(cx, |app, _| {
        app.terminals_state
            .terminals
            .iter()
            .map(|(id, terminal)| (id.clone(), terminal.view.entity_id()))
            .collect::<HashMap<_, _>>()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        let select = window
            .find(SharedString::from(format!(
                "select-session-{}",
                fixture.sessions[0]
            )))
            .bounds();
        let close = window
            .find(SharedString::from(format!(
                "close-session-{}",
                fixture.sessions[0]
            )))
            .bounds();
        assert!(select.origin.x + select.size.width <= px(240.));
        assert!(close.origin.x + close.size.width <= px(240.));
        window.click(
            SharedString::from(format!("select-session-{}", fixture.sessions[0])),
            cx,
        );
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "select-session-{}",
                    fixture.sessions[0]
                )))
                .selected(),
            Some(true)
        );
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "select-session-{}",
                    fixture.sessions[1]
                )))
                .selected(),
            Some(false)
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(
            app.navigation.active_session.as_deref(),
            Some(fixture.sessions[0].as_str())
        );
        assert_eq!(app.terminals_state.terminals.len(), 2);
        for (id, terminal) in &app.terminals_state.terminals {
            assert_eq!(before[id], terminal.view.entity_id());
        }
        assert_eq!(
            app.terminal().unwrap().read(cx).session().id(),
            fixture.sessions[0]
        );
    });
    assert!(fixture.backend.status(&fixture.sessions[1]).is_ok());
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn scrolling_a_long_checkout_preserves_terminal_identity_and_selection(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let top = fixture.sessions[1].as_str();
    let bottom = fixture.sessions[0].as_str();
    fixture.view.update(cx, |app, cx| {
        // Only the intervening rows share a shell. Both ends keep their own
        // live terminal so a click must focus the right PTY, not just a row.
        let terminals = &mut app.terminals_state.terminals;
        let source = &terminals[top];
        let (view, shell) = (source.view.clone(), source.shell.clone());
        let template = app.navigation.session(top).unwrap().clone();
        for index in 0..256 {
            let id = format!("worker-{index}");
            terminals.insert(
                id.clone(),
                LiveTerminal {
                    checkout_id: fixture.checkout.clone(),
                    view: view.clone(),
                    shell: shell.clone(),
                },
            );
            assert!(app.navigation.add_session(
                Session {
                    name: format!("Worker {index}"),
                    id,
                    ..template.clone()
                },
                None
            ));
        }
        app.navigation
            .move_session(bottom, &fixture.checkout, usize::MAX)
            .unwrap();
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        let scroll = app.frame.scroll.clone();
        let terminals = &app.terminals_state.terminals;
        let top_entity = terminals[top].view.entity_id();
        let bottom_entity = terminals[bottom].view.entity_id();
        assert!(scroll.max_offset().y > scroll.bounds().size.height);
        assert_eq!(
            window.find(format!("select-session-{top}")).selected(),
            Some(true)
        );

        for (offset, previous, target, entity) in [
            (-scroll.max_offset().y, top, bottom, bottom_entity),
            (px(0.), bottom, top, top_entity),
        ] {
            scroll.set_offset(gpui_kit::point(px(0.), offset));
            crate::sidebar::SESSION_PRESENTATIONS.set(0);
            window.render_frame(cx);
            // Count live status reads and row construction, not just the labels
            // that survive clipping. A partial row can straddle either edge.
            let built = crate::sidebar::SESSION_PRESENTATIONS.get();
            let capacity = (scroll.bounds().size.height.as_f32() / 26.).ceil() as usize + 1;
            assert!((1..=capacity).contains(&built), "built {built} rows");
            let button = format!("select-session-{target}");
            let row = window.find(button.clone());
            assert!(row.visible());
            assert_eq!(row.bounds().size.height, px(26.));
            assert_eq!(row.selected(), Some(false));
            // A jump must materialize the destination on this very frame.
            let name = window.find(format!("session-name-{target}")).bounds();
            assert!(name.intersects(&scroll.bounds()));
            let close = window.find(format!("close-session-{target}")).bounds();
            assert!(name.right() <= close.left(), "{name:?} overlaps {close:?}");
            assert_eq!(close.size.width, px(20.));
            assert_eq!(
                window
                    .find(format!("close-session-{previous}"))
                    .bounds()
                    .size,
                close.size
            );
            assert!(window
                .try_find(format!("session-name-{previous}"))
                .is_none());
            // Removing presentation must never discard the offscreen control.
            assert_eq!(
                window.find(format!("select-session-{previous}")).selected(),
                Some(true)
            );
            assert_eq!(
                fixture.view.read(cx).navigation.active_session.as_deref(),
                Some(previous)
            );

            window.click(button.clone(), cx);
            assert_eq!(window.find(button).selected(), Some(true));
            let app = fixture.view.read(cx);
            assert_eq!(app.navigation.active_session.as_deref(), Some(target));
            let terminal = app.terminal().unwrap();
            assert_eq!(terminal.entity_id(), entity);
            assert_eq!(terminal.read(cx).session().id(), target);
            assert!(terminal.read(cx).focus_handle(cx).is_focused(window));
        }

        // A clipped control is still a tab stop. Bringing its full row back
        // must not replace the handle that owns keyboard focus.
        scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y));
        window.blur(cx);
        window.render_frame(cx);
        let select = format!("select-session-{top}");
        let close = format!("close-session-{top}");
        assert!(!window.find(select.clone()).visible());
        for _ in 0..20 {
            window.focus_next(cx);
            window.render_frame(cx);
            if window.find(select.clone()).focused() == Some(true) {
                break;
            }
        }
        assert_eq!(window.find(select).focused(), Some(true));
        window.press("tab", cx);
        assert_eq!(window.find(close.clone()).focused(), Some(true));
        scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        window.render_frame(cx);
        let close = window.find(close);
        assert!(close.visible());
        assert_eq!(close.focused(), Some(true));
    })
    .unwrap();

    // Activating assistive technology after the jump must immediately
    // publish the hidden entries, not only the rows painted in the viewport.
    gpui_kit::VisualTestContext::from_window(fixture.handle, cx)
        .simulate_accessibility_activation();
    let nodes = super::tests::accessibility_nodes(cx, fixture.handle);
    // Labels can follow the same foreground program. Check cardinality
    // rather than assuming a saved name overrides a live process title.
    for prefix in ["Terminal session: ", "Close terminal session: "] {
        let count = nodes
            .values()
            .filter(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|name| name.starts_with(prefix))
            })
            .count();
        assert_eq!(count, 258, "mounted controls for {prefix}");
    }
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(window.try_find("session-name-worker-240").is_some());
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn checkout_fold_hides_controls_but_keeps_live_sessions_and_selection(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let active = fixture.sessions[1].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(
            SharedString::from(format!("fold-checkout-{}", fixture.checkout)),
            cx,
        );
        assert!(window
            .try_find(SharedString::from(format!("select-session-{active}")))
            .is_none());
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "fold-checkout-{}",
                    fixture.checkout
                )))
                .expanded(),
            Some(false)
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.folded_checkouts.contains(&fixture.checkout));
        assert_eq!(
            app.navigation.active_session.as_deref(),
            Some(active.as_str())
        );
        assert_eq!(app.terminals_state.terminals.len(), 2);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(
            SharedString::from(format!("fold-checkout-{}", fixture.checkout)),
            cx,
        );
        assert!(window
            .try_find(SharedString::from(format!("select-session-{active}")))
            .is_some());
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "fold-checkout-{}",
                    fixture.checkout
                )))
                .expanded(),
            Some(true)
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_rows_keep_close_controls_out_of_flow(cx: &mut TestAppContext) {
    // The action stays in the tab order but is an absolute overlay, so the name
    // has the same measured space at rest and while the pointer is over the row.
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    let name = SharedString::from(format!("select-session-{id}"));
    let action = SharedString::from(format!("close-session-{id}"));
    cx.update_window(fixture.handle, |_, window, cx| {
        let before = window.find(name.clone()).bounds();
        let close_before = window.find(action.clone()).bounds();
        assert_eq!(close_before.size.width, px(20.));
        window.hover(name.clone(), cx);
        let after = window.find(name).bounds();
        let close_after = window.find(action).bounds();
        assert_eq!(before.size.width, after.size.width);
        assert_eq!(close_before.origin.x, close_after.origin.x);
        assert_eq!(close_before.size.width, close_after.size.width);
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn panels_shortcut_captures_the_focused_terminal_without_losing_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let selected = fixture.sessions[1].clone();
    let shortcut = if cfg!(target_os = "macos") {
        "cmd-/"
    } else {
        "ctrl-/"
    };
    cx.update_window(fixture.handle, |_, window, cx| window.press(shortcut, cx))
        .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.navigation.panels_visible);
        assert_eq!(app.navigation.sidebar_width, 240.);
        assert_eq!(
            app.navigation.active_session.as_deref(),
            Some(selected.as_str())
        );
        assert_eq!(app.terminals_state.terminals.len(), 2);
    });
    cx.update_window(fixture.handle, |_, window, cx| window.press(shortcut, cx))
        .unwrap();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.navigation.panels_visible));
    assert!(fixture.backend.status(&selected).is_ok());
    dispose(&fixture, cx);
}

/// Git's own answer for a checkout whose change set is `files`.
///
/// The row's decision is a question about this list, so a test that pins the
/// decision does not need a repository behind it. The reads themselves are
/// pinned against real ones below.
fn status_of(files: &[(&str, &str)]) -> navigation::GitStatus {
    navigation::GitStatus {
        branch: Some("main".into()),
        head: Some("abc1234".into()),
        default_branch: "main".into(),
        requested_origin: navigation::DiffOrigin::DefaultBranch,
        origin: navigation::DiffOrigin::DefaultBranch,
        ahead_count: Some(0),
        files: files
            .iter()
            .map(|(path, status)| navigation::ChangedFile {
                path: (*path).into(),
                old_path: None,
                status: (*status).into(),
                additions: None,
                deletions: None,
            })
            .collect(),
    }
}

/// A live shell in a Git fixture's checkout, so a row that should show a
/// terminal has one to show and one to give the keyboard to.
fn add_terminal(fixture: &GitFixture, cx: &mut TestAppContext) -> String {
    let id = format!(
        "git-fixture-shell-{}-{}",
        std::process::id(),
        NEXT_SESSION.fetch_add(1, Ordering::Relaxed)
    );
    let checkout = fixture.checkout.clone();
    fixture.view.update(cx, |app, cx| {
        let mut config = TerminalSessionConfig::new(
            id.clone(),
            fixture.root.clone(),
            80,
            24,
            Some(PathBuf::from("/bin/sh")),
        );
        config.args = Some(vec!["-c".into(), "set -m; cat; :".into()]);
        config.status_interval = Duration::from_millis(20);
        let shell = app.terminals_state.owner.spawn(config).unwrap();
        let terminal =
            cx.new(|cx| TerminalView::new(shell.session.clone(), shell.metrics.clone(), cx));
        app.terminals_state.terminals.insert(
            id.clone(),
            LiveTerminal {
                checkout_id: checkout.clone(),
                view: terminal,
                shell,
            },
        );
        app.navigation.add_session(
            Session {
                id: id.clone(),
                checkout_id: checkout.clone(),
                name: "sh".into(),
                created_at: "test".into(),
                session_type: SessionType::Shell,
                status: SavedSessionStatus::Active,
            },
            Some(app.navigation.revision),
        );
    });
    id
}

/// A PNG header and a NUL: bytes Git will not measure as lines.
const PICTURE: [u8; 10] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];

/// Commit everything the fixture writes, under an identity of its own so the
/// machine running the suite is not asked for one.
pub(super) fn commit_all(root: &Path, message: &str) {
    run_git(root, &["add", "-A"]);
    run_git(
        root,
        &[
            "-c",
            "user.email=muster@example.test",
            "-c",
            "user.name=Muster",
            "commit",
            "--quiet",
            "-m",
            message,
        ],
    );
}

/// Read a checkout's change list the way the Changes tab does, and wait for it.
///
/// The tree asks for this read as it draws, so by the time a test has changed
/// anything the window is holding an answer from before. Asking again is what
/// the tab's button does, and it is what makes the row's decision a question
/// about the repository as it is now rather than as it was.
pub(super) async fn read_status(fixture: &GitFixture, checkout: &str, cx: &mut TestAppContext) {
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(checkout)
            .is_some_and(|status| !status.files.is_empty())
    })
    .await;
}

/// Forget what the window knows about a checkout's changes.
///
/// This is the state a row click meets for a checkout the window has not read
/// yet: the Files tree reads the active checkout as it draws, so without this a
/// fixture would answer every click from a read taken before the test wrote
/// anything.
fn forget_status(fixture: &GitFixture, checkouts: &[&str], cx: &mut TestAppContext) {
    fixture.view.update(cx, |app, _| {
        for checkout in checkouts {
            app.files_panel.git_status.remove(*checkout);
            // The tree's index is built with the status it indexes, so a window
            // that has forgotten the status has forgotten the index with it.
            app.files_panel.status_index.remove(*checkout);
            app.files_panel.git_status_errors.remove(*checkout);
        }
    });
}

/// One binary file, one empty file and one mode change: three changes that
/// count no lines at all, against a row that draws `+0 −0` for every one of
/// them. The change list is what the row's click reads, so it opens the change
/// set with the counts still at zero.
#[gpui_kit::test]
async fn a_row_with_no_line_counts_still_opens_its_change_set(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("tracked.txt"), "hello\n").unwrap();
    commit_all(&fixture.root, "tracked");
    run_git(
        &fixture.root,
        &["update-index", "--chmod=+x", "tracked.txt"],
    );
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    std::fs::write(fixture.root.join("empty.txt"), "").unwrap();
    read_status(&fixture, &fixture.checkout, cx).await;

    // The counts are settled first, so the click below meets a row honestly
    // advertising `+0 −0` and nothing else.
    fixture
        .view
        .update(cx, |app, cx| app.refresh_diff_totals(cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .contains_key(&fixture.checkout)
    })
    .await;
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.files_panel.diff_totals[&fixture.checkout]),
        DiffTotals {
            additions: 0,
            deletions: 0
        },
        "Git can count none of these three, which is not the same as there being none"
    );

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), None)),
            "a row whose counts are zero opened the terminal instead of its changes"
        );
        assert_eq!(app.files_panel.inspector_tab, InspectorTab::Changes);
        assert!(app.diff_pane.pending_row_choice.is_none());
        assert_eq!(
            app.files_panel.diff_totals[&fixture.checkout],
            DiffTotals {
                additions: 0,
                deletions: 0
            },
            "the change set was opened on the strength of a count the row does not have"
        );
        let status = &app.files_panel.git_status[&fixture.checkout];
        assert_eq!(status.files.len(), 3, "{status:?}");
        assert!(
            status
                .files
                .iter()
                .find(|file| file.path == "picture.png")
                .is_some_and(|file| file.additions.is_none()),
            "a binary file was given a line count nobody measured: {status:?}"
        );
    });
    close(&fixture, cx);
}

/// A click on a checkout the window has not read yet waits for Git rather than
/// calling it clean, and answers from what the read says.
#[gpui_kit::test]
async fn a_click_before_the_change_list_is_read_waits_for_it(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    forget_status(&fixture, &[&fixture.checkout], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.diff_pane.pending_row_choice.is_some(),
            "the click decided without asking Git"
        );
        assert!(
            app.diff_pane.open_diff.is_none() && !app.frame.focus_pending,
            "the click answered for a checkout nobody had read"
        );
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).diff_pane.pending_row_choice.is_none()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), None))
        );
        assert_eq!(app.files_panel.inspector_tab, InspectorTab::Changes);
    });
    close(&fixture, cx);
}

/// A commit the worktree is holding above the merge base is a change even
/// though its working tree is clean and its line counts are zero.
#[gpui_kit::test]
async fn a_committed_change_ahead_of_the_merge_base_opens_the_change_set(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (worktree, path) = add_worktree(&fixture, cx);
    std::fs::write(path.join("picture.png"), PICTURE).unwrap();
    commit_all(&path, "picture");
    read_status(&fixture, &worktree, cx).await;
    fixture
        .view
        .update(cx, |app, cx| app.refresh_diff_totals(cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .contains_key(&worktree)
    })
    .await;
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.files_panel.diff_totals[&worktree]),
        DiffTotals {
            additions: 0,
            deletions: 0
        }
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{worktree}"), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((worktree.clone(), None)),
            "a worktree whose change is committed but uncounted showed its terminal"
        );
        let status = &app.files_panel.git_status[&worktree];
        assert_eq!(status.ahead_count, Some(1), "{status:?}");
        assert_eq!(
            status.files.len(),
            1,
            "the commit this worktree holds is not in its change set: {status:?}"
        );
    });
    close(&fixture, cx);
}

/// Read the root listing again, for a fixture whose tree was drawn before the
/// test wrote anything into the checkout.
async fn read_root_listing(fixture: &GitFixture, path: &str, cx: &mut TestAppContext) {
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app
                .navigation
                .repos
                .iter()
                .find(|repo| repo.id == fixture.repo_id)
                .unwrap()
                .clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == path))
    })
    .await;
}

/// A checkout Git says is clean shows its terminal: once the read that says so
/// has answered, and while it has not, by waiting rather than by guessing.
#[gpui_kit::test]
async fn a_known_clean_checkout_shows_its_terminal(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    add_terminal(&fixture, cx);
    // The click arrives before the window knows, and is answered by the read.
    forget_status(&fixture, &[&fixture.checkout], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).diff_pane.pending_row_choice.is_none()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.read_with(cx, |app, cx| {
            assert!(
                app.diff_pane.open_diff.is_none(),
                "a clean checkout opened a change set"
            );
            assert!(
                app.terminal()
                    .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window)),
                "a clean checkout kept the keyboard away from its terminal"
            );
        });
    })
    .unwrap();
    // The second click is answered from what the window already knows, and asks
    // Git nothing.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        fixture.view.read_with(cx, |app, cx| {
            assert!(app.diff_pane.open_diff.is_none());
            assert!(app.diff_pane.pending_row_choice.is_none());
            assert!(!app
                .files_panel
                .git_status_running
                .contains(&fixture.checkout));
            assert!(app
                .terminal()
                .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window)));
        });
    })
    .unwrap();
    close(&fixture, cx);
}

/// A read that could not be made is said in the window rather than read as a
/// checkout with nothing in it.
#[gpui_kit::test]
async fn a_failed_change_read_is_said_rather_than_called_clean(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    // Without its Git metadata this checkout cannot be read at all, and the
    // change in it is one the read would otherwise have listed.
    std::fs::remove_dir_all(fixture.root.join(".git")).unwrap();
    forget_status(&fixture, &[&fixture.checkout], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .interaction
            .toasts
            .latest_error()
            .is_some()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.files_panel
                .git_status_errors
                .contains_key(&fixture.checkout),
            "the read did not fail, so this is not the case it was written for"
        );
        assert!(
            app.diff_pane.pending_row_choice.is_none(),
            "the click is still waiting on a read that already failed"
        );
        assert!(app.diff_pane.open_diff.is_none());
        assert!(!app.frame.focus_pending, "a failed read took the keyboard");
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("toast-stack").visible(),
            "the failure is in the state and not on screen"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A change list the window is still holding is not an answer to a question
/// asked after the read that would have confirmed it failed. A clean list is
/// not a clean checkout.
#[gpui_kit::test]
async fn a_clean_list_cached_before_a_failed_read_is_not_a_clean_checkout(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    add_terminal(&fixture, cx);
    // A real read, and the answer the window keeps: this checkout is clean.
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .contains_key(&fixture.checkout)
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.files_panel.git_status[&fixture.checkout]
                .files
                .is_empty(),
            "the list this test starts from is not clean, so the rest is not this case"
        );
    });
    // Git stops answering. The list above is what the panel still draws, and it
    // is older than the failure.
    std::fs::remove_dir_all(fixture.root.join(".git")).unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status_errors
            .contains_key(&fixture.checkout)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        fixture.view.read_with(cx, |app, cx| {
            assert!(
                app.files_panel.git_status.contains_key(&fixture.checkout),
                "the failed read dropped the list the decision is being taken against"
            );
            assert!(
                app.diff_pane.pending_row_choice.is_some(),
                "the click read the cached clean list as the newest answer and took it"
            );
            let terminal = app.terminal().expect("the checkout's own shell");
            assert!(
                !terminal.read(cx).focus_handle(cx).is_focused(window),
                "a read that failed put the keyboard where a clean answer would have put it"
            );
            assert!(app.diff_pane.open_diff.is_none());
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .interaction
            .toasts
            .latest_error()
            .is_some()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(app.diff_pane.pending_row_choice.is_none());
        assert!(app.diff_pane.open_diff.is_none());
        assert!(!app.frame.focus_pending, "a failed read took the keyboard");
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("toast-stack").visible(),
            "the failure is in the state and not on screen"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The same for a list that has changes in it: a failed read does not say the
/// change set is still there, so the row does not open one it cannot vouch for.
#[gpui_kit::test]
async fn a_cached_change_list_is_not_opened_after_the_read_behind_it_failed(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    read_status(&fixture, &fixture.checkout, cx).await;
    std::fs::remove_dir_all(fixture.root.join(".git")).unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status_errors
            .contains_key(&fixture.checkout)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        fixture.view.read_with(cx, |app, _| {
            assert!(
                !app.files_panel.git_status[&fixture.checkout]
                    .files
                    .is_empty(),
                "the list this test starts from is empty, so the rest is not this case"
            );
            assert!(
                app.diff_pane.open_diff.is_none(),
                "a read that failed still opened the change set it left behind"
            );
            assert!(
                app.diff_pane.pending_row_choice.is_some(),
                "the click took the cached list as an answer no read has confirmed"
            );
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .interaction
            .toasts
            .latest_error()
            .is_some()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(app.diff_pane.pending_row_choice.is_none());
        assert!(app.diff_pane.open_diff.is_none());
        assert!(!app.frame.focus_pending);
    });
    close(&fixture, cx);
}

/// Two clicks, one turn: the read the first one started must not navigate back
/// to the checkout the second one left behind.
#[gpui_kit::test]
async fn a_late_read_does_not_navigate_back_to_the_checkout_left_behind(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (worktree, path) = add_worktree(&fixture, cx);
    // Both checkouts have changes, so the two answers disagree about the surface.
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    std::fs::write(path.join("picture.png"), PICTURE).unwrap();
    forget_status(&fixture, &[&fixture.checkout, &worktree], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        // Nothing has had a chance to answer yet: both clicks are in one turn.
        window.click(format!("select-checkout-{worktree}"), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).diff_pane.open_diff == Some((worktree.clone(), None))
    })
    .await;
    // Every read has landed by now, including the one for the checkout the
    // person left behind, and none of them navigated back to it.
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.files_panel.git_status.contains_key(&fixture.checkout));
        assert!(app.diff_pane.pending_row_choice.is_none());
        assert_eq!(app.diff_pane.open_diff, Some((worktree.clone(), None)));
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(worktree.as_str())
        );
    });
    close(&fixture, cx);
}

/// The person naming a terminal while the read is on its way gets that terminal.
#[gpui_kit::test]
async fn a_late_read_does_not_take_the_terminal_the_person_asked_for(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let session = add_terminal(&fixture, cx);
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    forget_status(&fixture, &[&fixture.checkout], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        window.click(format!("select-session-{session}"), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| !status.files.is_empty())
    })
    .await;
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.read_with(cx, |app, cx| {
            assert!(app.diff_pane.pending_row_choice.is_none());
            assert!(
                app.diff_pane.open_diff.is_none(),
                "a late read put a change set over the terminal the person chose"
            );
            assert_eq!(
                app.navigation.active_session.as_deref(),
                Some(session.as_str())
            );
            assert!(
                app.terminal()
                    .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window)),
                "the terminal the person asked for did not keep the keyboard"
            );
        });
    })
    .unwrap();
    close(&fixture, cx);
}

/// The same for a document: a file opened in the tree while the read is on its
/// way stays the surface.
#[gpui_kit::test]
async fn a_late_read_does_not_take_the_document_the_person_asked_for(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("note.txt"), "hello\n").unwrap();
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    // The tree's own listing, so the file row below is a real target rather
    // than a call into the window.
    read_root_listing(&fixture, "note.txt", cx).await;
    forget_status(&fixture, &[&fixture.checkout], cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
        window.click("file-control:note.txt", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| !status.files.is_empty())
    })
    .await;
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.diff_pane.pending_row_choice.is_none());
        assert!(
            app.diff_pane.open_diff.is_none(),
            "a late read put a change set over the document being read"
        );
    });
    close(&fixture, cx);
}

/// A plain directory has no change set to have. That is an answer, and the row
/// does not wait for a Git read that would never come.
#[gpui_kit::test]
fn a_plain_directory_row_still_shows_its_terminal(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{}", fixture.checkout), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.diff_pane.pending_row_choice.is_none(),
            "a plain folder is waiting for a Git read that will never answer"
        );
        assert!(app.diff_pane.open_diff.is_none());
        assert!(app.document_pane.open_document.is_none());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.read_with(cx, |app, cx| {
            assert!(
                app.terminal()
                    .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window)),
                "a plain folder's row did not give the keyboard to its terminal"
            );
        });
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn the_worktree_action_uses_git_status_even_without_line_totals(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let label = format!("select-checkout-{}", fixture.checkout);
    // A checkout with a change set opens it rather than whatever the window was
    // showing. The line counts beside the row are presentation and play no part
    // in that: this row's own are zero.
    fixture.view.update(cx, |app, _| {
        app.files_panel.diff_totals.insert(
            fixture.checkout.clone(),
            DiffTotals {
                additions: 0,
                deletions: 0,
            },
        );
        app.files_panel
            .git_status
            .insert(fixture.checkout.clone(), status_of(&[("change.txt", "M")]));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(label.clone(), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), None)),
            "a row with a change set opened the terminal instead of them"
        );
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(&*fixture.checkout)
        );
        assert_eq!(app.files_panel.inspector_tab, InspectorTab::Changes);
    });
    // A checkout Git says is clean keeps the view it had: the terminal.
    fixture.view.update(cx, |app, _| {
        app.files_panel
            .git_status
            .insert(fixture.checkout.clone(), status_of(&[]));
        app.diff_pane.open_diff = Some((fixture.checkout.clone(), None));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(label, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.diff_pane.open_diff.is_none(),
            "a clean row invented a change set"
        );
        assert!(app.document_pane.open_document.is_none());
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn compact_root_folds_by_name_and_opens_changes_by_counts(cx: &mut TestAppContext) {
    check_worktree_targets(cx, true, true).await;
}

#[gpui_kit::test]
async fn tree_rows_fold_by_name_and_open_changes_by_counts(cx: &mut TestAppContext) {
    check_worktree_targets(cx, false, false).await;
    check_worktree_targets(cx, true, false).await;
}

async fn check_worktree_targets(cx: &mut TestAppContext, open: bool, compact: bool) {
    // A single repository cannot be dragged, even when the press leaks to the row.
    let directory = tempfile::tempdir().unwrap();
    let extra = navigation::open_directory(directory.path()).unwrap();
    let fixture = open_git_with(cx, |navigation| navigation.merge(extra, false));
    let id = &fixture.checkout;
    std::fs::write(fixture.root.join("changed.txt"), "changed\n").unwrap();
    read_status(&fixture, id, cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.switch_sidebar_view(open);
            app.frame.appearance.compact_open_items = compact;
            app.navigation.pin_view(ViewPin {
                checkout_id: id.clone(),
                kind: ViewKind::Preview,
                path: Some("changed.txt".into()),
            });
            app.files_panel.diff_totals.insert(
                id.clone(),
                DiffTotals {
                    additions: 1,
                    deletions: 0,
                },
            );
            cx.notify();
        });
        window.render_frame(cx);
        let summary = window.find(format!("change-count-{id}")).bounds().center();
        for (target, folded) in [("checkout-name", true), ("checkout-glyph", false)] {
            window.click(format!("{target}-{id}"), cx);
            window.render_frame(cx);
            let app = fixture.view.read(cx);
            assert_eq!(app.navigation.folded_checkouts.contains(id), folded);
            assert!(app.diff_pane.open_diff.is_none());
        }
        window.hover(format!("checkout-name-{id}"), cx);
        window.render_frame(cx);
        let figures = window.find(format!("diff-figures-{id}")).bounds().center();
        let action = window.find(format!("select-checkout-{id}")).bounds();
        assert!(
            action.contains(&summary),
            "hover lost the file count target"
        );
        assert!(action.contains(&figures));
        pointer_down(window, figures, cx);
        let app = fixture.view.read(cx);
        assert!(app.interaction.sidebar_drag.is_none());
        assert_eq!(app.diff_pane.open_diff, Some((id.clone(), None)));
        let revision = app.navigation.revision;
        pointer_up(window, figures, cx);
        let app = fixture.view.read(cx);
        assert!(!app.navigation.folded_checkouts.contains(id));
        assert_eq!(app.navigation.revision, revision, "release selected twice");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn compact_binary_changes_have_a_visible_target_without_line_counts(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let id = &fixture.checkout;
    std::fs::write(fixture.root.join("picture.png"), PICTURE).unwrap();
    read_status(&fixture, id, cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.switch_sidebar_view(true);
            app.frame.appearance.compact_open_items = true;
            app.navigation.pin_view(ViewPin {
                checkout_id: id.clone(),
                kind: ViewKind::Preview,
                path: Some("picture.png".into()),
            });
            app.navigation.folded_checkouts.insert(id.clone());
            cx.notify();
        });
        window.render_frame(cx);
        window.click(format!("checkout-action-icon-{id}"), cx);
        let app = fixture.view.read(cx);
        assert!(app.navigation.folded_checkouts.contains(id));
        assert_eq!(app.diff_pane.open_diff, Some((id.clone(), None)));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn pressing_live_line_totals_opens_the_worktree_diff(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("changed.txt"), "changed\n").unwrap();
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture
        .view
        .update(cx, |app, cx| app.refresh_diff_totals(cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .diff_totals
            .get(&fixture.checkout)
            .is_some_and(|totals| totals.additions > 0)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // The figures answer on the pointer going down, which is the row's own
        // gesture rather than the toolkit's click, and they are open under the
        // pointer, which is where a person finds them.
        window.hover(format!("select-checkout-{}", fixture.checkout), cx);
        window.render_frame(cx);
        let figures = window
            .find(format!("diff-figures-{}", fixture.checkout))
            .bounds();
        pointer_down(window, figures.center(), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), None))
        );
    });
    close(&fixture, cx);
}

/// A terminal that was asked for is the view, even over a preview, and a preview
/// opened while its shell was spawning is not taken back when that shell lands.
#[gpui_kit::test]
async fn a_new_terminal_takes_the_preview_and_a_later_preview_keeps_the_keyboard(
    cx: &mut TestAppContext,
) {
    let fixture = open(cx);
    let preview = |path: &str| {
        DocumentPreview::Text(muster_core::files::FilePreview {
            path: path.to_owned(),
            text: "preview\n".into(),
        })
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.document_pane.open_document =
                Some((fixture.checkout.clone(), preview("first.txt")));
            cx.notify();
        });
        window.render_frame(cx);
        window.click(format!("new-terminal-{}", fixture.checkout), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.open_document.is_none(),
            "the request left the preview it was meant to replace on screen"
        );
        assert_eq!(app.navigation.pending.len(), 1);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).terminals_state.terminals.len() == 3
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        let active = app.navigation.active_session.clone().unwrap();
        assert!(app.terminals_state.terminals.contains_key(&active));
        assert!(app.document_pane.open_document.is_none());
    });
    // Now the other half of the race: the preview is opened while that shell is
    // still spawning, and it is still there when the shell lands.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.request_terminal(&fixture.checkout, window, cx)
        });
        fixture.view.update(cx, |app, cx| {
            app.document_pane.open_document =
                Some((fixture.checkout.clone(), preview("second.txt")));
            app.document_pane.document_request = app.document_pane.document_request.wrapping_add(1);
            cx.notify();
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).terminals_state.terminals.len() == 4
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.document_pane
                .open_document
                .as_ref()
                .map(|(_, preview)| preview.path()),
            Some("second.txt"),
            "a terminal that finished spawning took a preview opened after it"
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            !fixture
                .view
                .read_with(cx, |app, cx| app.terminal().is_some_and(|terminal| {
                    terminal.read(cx).focus_handle(cx).is_focused(window)
                })),
            "a late terminal took the keyboard from the preview the person is reading"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn terminal_menu_rename_and_stale_actions_recheck_the_source(cx: &mut TestAppContext) {
    for state in ["ready", "closing", "moved"] {
        let fixture = open(cx);
        let id = fixture.sessions[0].clone();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.right_click(format!("select-session-{id}"), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let rename = window.within("items").find(0usize);
            assert!(rename.visible());
            // Model a press that started before a background move. The
            // old menu may be unmounted before release; don't look it up
            // again under a different checkout or click the new row.
            let position = rename.bounds().center();
            pointer_move(window, position, None, cx);
            pointer_down(window, position, cx);
            fixture.view.update(cx, |app, _| {
                if state == "closing" {
                    app.interaction.closing_sessions.insert(id.clone());
                } else if state == "moved" {
                    let mut other = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                    other.id = "follow-worktree".into();
                    other.is_primary = false;
                    other.sessions.clear();
                    app.navigation.repos[0].checkouts.push(other);
                    app.navigation
                        .move_session(&id, "follow-worktree", 0)
                        .unwrap();
                    app.terminals_state
                        .terminals
                        .get_mut(&id)
                        .unwrap()
                        .checkout_id = "follow-worktree".into();
                }
            });
            pointer_up(window, position, cx);
            window.render_frame(cx);
            assert_eq!(
                fixture.view.read(cx).interaction.editing.is_some(),
                state == "ready"
            );
            if state == "ready" {
                window.press("escape", cx);
            }
            fixture.view.update(cx, |app, _| {
                app.interaction.closing_sessions.remove(&id);
            });
        })
        .unwrap();
        cx.run_until_parked();
        dispose(&fixture, cx);
    }
}

#[gpui_kit::test]
fn double_click_rename_accepts_enter_and_escape_discards_edit(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[1].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.double_click(SharedString::from(format!("select-session-{id}")), cx);
        window.input("renamed", cx);
        window.press("enter", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.interaction.editing.is_none());
        assert_eq!(app.navigation.session(&id).unwrap().name, "renamed");
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.double_click(SharedString::from(format!("select-session-{id}")), cx);
        window.input("discarded", cx);
        window.press("escape", cx);
    })
    .unwrap();
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .navigation
            .session(&id)
            .unwrap()
            .name
            .clone()),
        "renamed"
    );
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn moving_a_row_preserves_pty_and_view_identity(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let target_dir = tempfile::tempdir().unwrap();
    let repo = Repo::plain(target_dir.path(), "target").unwrap();
    let target = repo.checkouts[0].id.clone();
    let id = fixture.sessions[0].clone();
    let entity = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[&id].view.entity_id()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.merge(
                navigation::OpenedDirectory {
                    repo,
                    checkout_id: target.clone(),
                },
                false,
            );
            app.move_terminal(&id, &target, 0, window, cx);
        });
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.terminals_state.terminals[&id].view.entity_id(), entity);
        assert_eq!(app.navigation.session(&id).unwrap().checkout_id, target);
        assert_eq!(app.navigation.active_session.as_deref(), Some(id.as_str()));
        assert!(app
            .interaction
            .toasts
            .latest_info()
            .unwrap()
            .contains("no cd was sent"));
    });
    assert!(fixture.backend.status(&id).is_ok());
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_drag_reorders_a_terminal_and_retains_its_pty(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    let other = fixture.sessions[1].clone();
    let entity = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[&id].view.entity_id()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        let from_bounds = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds();
        let to_bounds = window
            .find(SharedString::from(format!("select-session-{other}")))
            .bounds();
        drag_pointer(
            window,
            from_bounds.center(),
            gpui_kit::point(to_bounds.center().x, to_bounds.bottom() - px(3.)),
            cx,
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = &app.navigation.checkout(&fixture.checkout).unwrap().sessions;
        assert_eq!(order[0].id, other);
        assert_eq!(order[1].id, id);
        assert_eq!(
            app.navigation.active_session.as_deref(),
            Some(other.as_str())
        );
        assert_eq!(app.terminals_state.terminals[&id].view.entity_id(), entity);
    });
    assert!(fixture.backend.status(&id).is_ok());
    assert!(fixture.backend.status(&other).is_ok());
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_drag_crosses_a_preview_without_changing_the_live_session_index(cx: &mut TestAppContext) {
    for down in [true, false] {
        let fixture = open(cx);
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let second = app
                    .navigation
                    .session(&fixture.sessions[1])
                    .unwrap()
                    .clone();
                app.navigation.remove_session(&second.id);
                app.navigation.preview_view(ViewPin {
                    checkout_id: fixture.checkout.clone(),
                    kind: ViewKind::Preview,
                    path: Some("code.rs".into()),
                });
                assert!(app.navigation.add_session(second, None));
                cx.notify();
            });
            window.render_frame(cx);
            let first = format!("select-session-{}", fixture.sessions[0]);
            let second = format!("select-session-{}", fixture.sessions[1]);
            let a = window.find(first.clone()).bounds();
            let b = window.find(second.clone()).bounds();
            let (from, to) = if down {
                (a.center(), gpui_kit::point(b.center().x, b.top() + px(3.)))
            } else {
                (
                    b.center(),
                    gpui_kit::point(a.center().x, a.bottom() - px(3.)),
                )
            };
            pointer_down(window, from, cx);
            pointer_move(window, to, Some(MouseButton::Left), cx);
            let file = window.find("select-view-code.rs").bounds();
            if down {
                assert!(file.bottom() <= to.y && to.y < window.find(second.clone()).bounds().top());
            } else {
                assert!(a.bottom() + px(crate::theme::compact::ROW_HEIGHT) <= file.top());
            }
            pointer_up(window, to, cx);
            let file = window.find("select-view-code.rs").bounds();
            let a = window.find(first).bounds();
            let b = window.find(second).bounds();
            assert!(a.bottom() <= b.top());
            if down {
                assert!(file.bottom() <= a.top());
            } else {
                assert!(b.bottom() <= file.top());
            }
        })
        .unwrap();
        dispose(&fixture, cx);
    }
}

#[gpui_kit::test]
fn sidebar_drag_appends_the_only_session_past_a_pending_launch(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.remove_session(&fixture.sessions[1]);
            app.navigation
                .reserve_terminal("pending", &fixture.checkout);
            cx.notify();
        });
        window.render_frame(cx);
        let first = format!("select-session-{}", fixture.sessions[0]);
        let append = format!("new-terminal-{}", fixture.checkout);
        let from = window.find(first).bounds().center();
        let to = window.find(append.clone()).bounds().center();
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        assert!(to.y < window.find(append).bounds().top());
        pointer_up(window, to, cx);
        assert!(fixture
            .view
            .read(cx)
            .navigation
            .pending_slot(&fixture.checkout, 0));
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_drag_lands_after_the_preview_at_the_append_marker(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let preview = ViewPin {
        checkout_id: fixture.checkout.clone(),
        kind: ViewKind::Preview,
        path: Some("code.rs".into()),
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.preview_view(preview.clone());
            cx.notify();
        });
        window.render_frame(cx);
        let first = format!("select-session-{}", fixture.sessions[0]);
        let second = format!("select-session-{}", fixture.sessions[1]);
        let append = format!("new-terminal-{}", fixture.checkout);
        let from = window.find(first.clone()).bounds().center();
        let to = window.find(append.clone()).bounds().center();
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        assert!(window.find("select-view-code.rs").bounds().bottom() <= to.y);
        assert!(to.y < window.find(append).bounds().top());
        pointer_up(window, to, cx);
        let file = window.find("select-view-code.rs").bounds();
        assert!(window.find(second).bounds().bottom() <= file.top());
        assert!(file.bottom() <= window.find(first).bounds().top());
        assert!(fixture.view.read(cx).navigation.is_preview(&preview));
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_drag_moves_a_terminal_to_another_checkout_without_restarting_it(
    cx: &mut TestAppContext,
) {
    let fixture = open(cx);
    let target_dir = tempfile::tempdir().unwrap();
    let repo = Repo::plain(target_dir.path(), "target").unwrap();
    let target = repo.checkouts[0].id.clone();
    let id = fixture.sessions[0].clone();
    let entity = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[&id].view.entity_id()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.merge(
                navigation::OpenedDirectory {
                    repo,
                    checkout_id: target.clone(),
                },
                false,
            );
            cx.notify();
        });
        window.render_frame(cx);
        let from = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds()
            .center();
        let to = window
            .find(SharedString::from(format!("new-terminal-{target}")))
            .bounds()
            .center();
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        assert_eq!(
            fixture
                .view
                .read(cx)
                .interaction
                .sidebar_drag
                .as_ref()
                .and_then(|drag| drag.target.as_ref())
                .map(|target| match target {
                    SidebarDropTarget::Terminal {
                        checkout_id, index, ..
                    } => {
                        (checkout_id.as_str(), *index)
                    }
                    SidebarDropTarget::Workdir { .. } => ("", 0),
                }),
            Some((target.as_str(), 0))
        );
        pointer_up(window, to, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.navigation.session(&id).unwrap().checkout_id, target);
        assert_eq!(
            app.navigation.checkout(&fixture.checkout).unwrap().sessions[0].id,
            fixture.sessions[1]
        );
        assert_eq!(app.navigation.checkout(&target).unwrap().sessions[0].id, id);
        assert_eq!(app.terminals_state.terminals[&id].checkout_id, target);
        assert_eq!(app.terminals_state.terminals[&id].view.entity_id(), entity);
        assert_eq!(app.navigation.active_session.as_deref(), Some(id.as_str()));
    });
    assert!(fixture.backend.status(&id).is_ok());
    assert!(fixture.backend.status(&fixture.sessions[1]).is_ok());
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_click_stays_a_click_below_the_five_pixel_drag_threshold(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    let other = fixture.sessions[1].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        let bounds = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds();
        let from = bounds.center();
        let near = gpui_kit::point(from.x + px(4.), from.y);
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, near, Some(MouseButton::Left), cx);
        assert!(
            !fixture
                .view
                .read(cx)
                .interaction
                .sidebar_drag
                .as_ref()
                .unwrap()
                .started
        );
        pointer_up(window, near, cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
        assert_eq!(
            fixture.view.read(cx).navigation.active_session.as_deref(),
            Some(id.as_str())
        );

        let from = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds()
            .center();
        let threshold = gpui_kit::point(from.x + px(5.), from.y);
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, threshold, Some(MouseButton::Left), cx);
        assert!(
            fixture
                .view
                .read(cx)
                .interaction
                .sidebar_drag
                .as_ref()
                .unwrap()
                .started
        );
        window.press("escape", cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
        pointer_up(window, threshold, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = &app.navigation.checkout(&fixture.checkout).unwrap().sessions;
        assert_eq!(order[0].id, id);
        assert_eq!(order[1].id, other);
        assert_eq!(app.navigation.active_session.as_deref(), Some(id.as_str()));
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn sidebar_drag_autoscrolls_near_the_scroll_viewport_edge(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    let directory = tempfile::tempdir().unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            for index in 0..36 {
                let path = directory.path().join(format!("root-{index}"));
                std::fs::create_dir(&path).unwrap();
                let repo = Repo::plain(&path, format!("extra-{index}")).unwrap();
                let checkout_id = repo.checkouts[0].id.clone();
                app.navigation
                    .merge(navigation::OpenedDirectory { repo, checkout_id }, false);
            }
            cx.notify();
        });
        window.render_frame(cx);
        assert!(fixture.view.read(cx).frame.scroll.max_offset().y > px(0.));
        let from = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds()
            .center();
        let viewport = fixture.view.read(cx).frame.scroll.bounds();
        let edge = gpui_kit::point(from.x, viewport.bottom() - px(4.));
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, edge, Some(MouseButton::Left), cx);
        for _ in 0..3 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        assert!(fixture.view.read(cx).frame.scroll.offset().y < px(0.));
        window.press("escape", cx);
        pointer_up(window, edge, cx);
    })
    .unwrap();
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .navigation
            .session(&id)
            .unwrap()
            .checkout_id
            .clone()),
        fixture.checkout
    );
    assert!(fixture.backend.status(&id).is_ok());
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn escape_cancels_a_sidebar_drag_without_reordering_or_selecting_the_drop_row(
    cx: &mut TestAppContext,
) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    let other = fixture.sessions[1].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        let from = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds()
            .center();
        let target = window
            .find(SharedString::from(format!("select-session-{other}")))
            .bounds();
        let to = gpui_kit::point(target.center().x, target.bottom() - px(3.));
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        assert!(
            fixture
                .view
                .read(cx)
                .interaction
                .sidebar_drag
                .as_ref()
                .unwrap()
                .started
        );
        window.press("escape", cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
        pointer_up(window, to, cx);

        let from = window
            .find(SharedString::from(format!("select-session-{id}")))
            .bounds()
            .center();
        let target = window
            .find(SharedString::from(format!("select-session-{other}")))
            .bounds();
        let to = gpui_kit::point(target.center().x, target.bottom() - px(3.));
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        assert!(
            fixture
                .view
                .read(cx)
                .interaction
                .sidebar_drag
                .as_ref()
                .unwrap()
                .started
        );
        pointer_exit(window, to, cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = &app.navigation.checkout(&fixture.checkout).unwrap().sessions;
        assert_eq!(order[0].id, id);
        assert_eq!(order[1].id, other);
        assert_eq!(
            app.navigation.active_session.as_deref(),
            Some(other.as_str())
        );
    });
    dispose(&fixture, cx);
}

/// A workdir is picked up and put down in another place in the panel.
#[gpui_kit::test]
fn compact_drag_accepts_the_second_worktree_as_a_repo_target(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (second, _) = add_worktree(&fixture, cx);
    let directory = tempfile::tempdir().unwrap();
    let repo = Repo::plain(directory.path(), "extra").unwrap();
    let extra = repo.id.clone();
    let checkout_id = repo.checkouts[0].id.clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.switch_sidebar_view(true);
            app.frame.appearance.compact_open_items = true;
            app.navigation.merge(
                navigation::OpenedDirectory {
                    repo,
                    checkout_id: checkout_id.clone(),
                },
                false,
            );
            for id in [&fixture.checkout, &second, &checkout_id] {
                app.navigation.pin_view(ViewPin {
                    checkout_id: id.clone(),
                    kind: ViewKind::Preview,
                    path: Some("file.txt".into()),
                });
            }
            cx.notify();
        });
        window.render_frame(cx);
        let from = window.find(format!("fold-repo-{extra}")).bounds().center();
        let target = window.find(format!("select-checkout-{second}")).bounds();
        drag_pointer(
            window,
            from,
            gpui_kit::point(target.center().x, target.top() + px(3.)),
            cx,
        );
    })
    .unwrap();
    fixture
        .view
        .read_with(cx, |app, _| assert_eq!(app.navigation.repos[0].id, extra));
    cx.update_window(fixture.handle, |_, window, cx| {
        let fold = format!("fold-checkout-{second}");
        let from = window.find(fold.clone()).bounds().center();
        // Cross the drag threshold but release inside the same chevron.
        drag_pointer(window, from, gpui_kit::point(from.x, from.y + px(6.)), cx);
        assert!(!fixture
            .view
            .read(cx)
            .navigation
            .folded_checkouts
            .contains(&second));

        let target = window.find(format!("fold-repo-{extra}")).bounds();
        drag_pointer(
            window,
            from,
            gpui_kit::point(target.center().x, target.top() + px(3.)),
            cx,
        );
        let app = fixture.view.read(cx);
        assert_eq!(app.navigation.repos[0].id, fixture.repo_id);
        assert!(!app.navigation.folded_checkouts.contains(&second));
        window.click(fold, cx);
        assert!(fixture
            .view
            .read(cx)
            .navigation
            .folded_checkouts
            .contains(&second));

        window.render_frame(cx);
        let actions = window
            .find(format!("worktree-actions-{second}"))
            .bounds()
            .center();
        pointer_move(window, actions, None, cx);
        pointer_down(window, actions, cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
        pointer_up(window, actions, cx);
        assert!(fixture.view.read(cx).dialogs.worktree_removal.is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn a_workdir_row_is_dragged_to_another_place_in_the_panel(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let directory = tempfile::tempdir().unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            for index in 0..2 {
                let path = directory.path().join(format!("extra-{index}"));
                std::fs::create_dir(&path).unwrap();
                let repo = Repo::plain(&path, format!("extra-{index}")).unwrap();
                let checkout_id = repo.checkouts[0].id.clone();
                app.navigation
                    .merge(navigation::OpenedDirectory { repo, checkout_id }, false);
            }
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    let ids = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(ids.len(), 3);
    cx.update_window(fixture.handle, |_, window, cx| {
        // The last workdir is picked up and put down above the one before it.
        let from = window
            .find(SharedString::from(format!("fold-repo-{}", ids[2])))
            .bounds()
            .center();
        let target = window
            .find(SharedString::from(format!("fold-repo-{}", ids[1])))
            .bounds();
        let to = gpui_kit::point(target.center().x, target.top() + px(3.));
        drag_pointer(window, from, to, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = app
            .navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(order, vec![ids[0].clone(), ids[2].clone(), ids[1].clone()]);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        // The lower half of a heading is the place below that workdir, so
        // the first one goes under the one it is dropped on.
        let from = window
            .find(SharedString::from(format!("fold-repo-{}", ids[0])))
            .bounds()
            .center();
        let target = window
            .find(SharedString::from(format!("fold-repo-{}", ids[2])))
            .bounds();
        let to = gpui_kit::point(target.center().x, target.bottom() - px(3.));
        drag_pointer(window, from, to, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = app
            .navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(order, vec![ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    });
    dispose(&fixture, cx);
}

/// The workdir's menu does not move the workdir: the panel's order is the
/// drag's.
#[gpui_kit::test]
fn the_workdir_menu_does_not_move_the_workdir(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let directory = tempfile::tempdir().unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            for index in 0..2 {
                let path = directory.path().join(format!("extra-{index}"));
                std::fs::create_dir(&path).unwrap();
                let repo = Repo::plain(&path, format!("extra-{index}")).unwrap();
                let checkout_id = repo.checkouts[0].id.clone();
                app.navigation
                    .merge(navigation::OpenedDirectory { repo, checkout_id }, false);
            }
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    let ids = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(ids.len(), 3);
    cx.update_window(fixture.handle, |_, window, cx| {
        // The menu of the middle workdir, which has a place to move to in the
        // panel: the menu does not offer it.
        window.hover(format!("fold-repo-{}", ids[1]), cx);
        window.click(format!("actions-{}", ids[1]), cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // The one thing the menu holds is the workdir's own removal, at index
        // 0. Nothing is drawn after it.
        assert!(
            window.within("items").try_find(1usize).is_none(),
            "the workdir's menu does not move the workdir"
        );
        window.within("items").click(0usize, cx);
    })
    .unwrap();
    // And what the menu does offer asks before the workdir leaves the panel.
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    fixture.view.read_with(cx, |app, _| {
        let order = app
            .navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(order, vec![ids[0].clone(), ids[1].clone(), ids[2].clone()]);
    });
    dispose(&fixture, cx);
}

const TEST_CONFIRMATION_CHOICES: &[(&str, gpui_kit::component::button::ButtonVariant)] = &[
    (
        "Cancel",
        gpui_kit::component::button::ButtonVariant::Default,
    ),
    (
        "Confirm",
        gpui_kit::component::button::ButtonVariant::Danger,
    ),
];

#[gpui_kit::test]
fn workspace_recovery_hides_start_fresh_for_unsafe_paths(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("original");
    std::fs::write(&target, "broken").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let hard_link = dir.path().join("hard-link");
    std::fs::hard_link(&target, &hard_link).unwrap();
    for path in [link, hard_link, dir.path().to_owned()] {
        let error = WorkspaceLoadError::new(&path, navigation::load(&path).unwrap_err());
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                app.offer_workspace_recovery(path, error, window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        assert!(confirmation_open(fixture.handle, cx));
        cx.update_window(fixture.handle, |_, window, _| {
            assert_eq!(
                window.find(("confirmation-choice", 1usize)).label(),
                Some("Open folder")
            );
            assert!(window.try_find(("confirmation-choice", 2usize)).is_none());
        })
        .unwrap();
        answer_confirmation(fixture.handle, "Don’t save", cx);
        cx.run_until_parked();
    }
    assert_eq!(std::fs::read(target).unwrap(), b"broken");
}

#[gpui_kit::test]
fn workspace_recovery_requires_confirmation_before_moving_the_original(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native-workspace.json");
    std::fs::write(&path, "broken").unwrap();
    let offer = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let error = WorkspaceLoadError::new(&path, "Invalid workspace".into());
                app.offer_workspace_recovery(path.clone(), error, window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        assert!(confirmation_open(fixture.handle, cx));
    };
    offer(cx);
    answer_confirmation(fixture.handle, "Don’t save", cx);
    cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    offer(cx);
    answer_confirmation(fixture.handle, "Start fresh…", cx);
    cx.run_until_parked();
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[gpui_kit::test]
fn confirmation_escape_cancels_once_and_restores_focus(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let target = format!("select-session-{}", fixture.sessions[0]);
    let answers = Rc::new(RefCell::new(Vec::new()));
    let recorded_answers = answers.clone();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.blur(cx);
        window.focus_next(cx);
        window.render_frame(cx);
        for _ in 0..20 {
            if window.find(target.clone()).focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(window.find(target.clone()).focused(), Some(true));

        crate::confirmation::ask(
            window,
            cx,
            "Test confirmation",
            "No action will be performed.",
            TEST_CONFIRMATION_CHOICES,
            move |choice, _, _| recorded_answers.borrow_mut().push(choice),
        );
        window.render_frame(cx);
        assert!(window.try_find("dialog").is_some());

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("dialog").is_none());
        assert_eq!(window.find(target.clone()).focused(), Some(true));
    })
    .unwrap();

    assert_eq!(*answers.borrow(), [0]);
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn confirmation_unqualified_enter_cancels_without_confirming(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let answers = Rc::new(RefCell::new(Vec::new()));
    let recorded_answers = answers.clone();

    cx.update_window(fixture.handle, |_, window, cx| {
        crate::confirmation::ask(
            window,
            cx,
            "Test confirmation",
            "No action will be performed.",
            TEST_CONFIRMATION_CHOICES,
            move |choice, _, _| recorded_answers.borrow_mut().push(choice),
        );
        window.render_frame(cx);
        assert_ne!(
            window
                .within("dialog")
                .find(("confirmation-choice", 1usize))
                .focused(),
            Some(true),
            "the affirmative choice must not already be focused"
        );

        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.try_find("dialog").is_none());
    })
    .unwrap();

    assert_eq!(*answers.borrow(), [0]);
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn tab_focused_confirmation_choice_answers_once_on_enter(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let answers = Rc::new(RefCell::new(Vec::new()));
    let recorded_answers = answers.clone();

    cx.update_window(fixture.handle, |_, window, cx| {
        crate::confirmation::ask(
            window,
            cx,
            "Test confirmation",
            "No action will be performed.",
            TEST_CONFIRMATION_CHOICES,
            move |choice, _, _| recorded_answers.borrow_mut().push(choice),
        );
        window.render_frame(cx);
        let affirmative = ("confirmation-choice", 1usize);
        assert_ne!(
            window.within("dialog").find(affirmative).focused(),
            Some(true),
            "the test must Tab to the affirmative choice"
        );
        for _ in 0..3 {
            window.press("tab", cx);
            if window.within("dialog").find(affirmative).focused() == Some(true) {
                break;
            }
        }
        assert_eq!(
            window.within("dialog").find(affirmative).focused(),
            Some(true),
            "Tab must focus the affirmative choice"
        );

        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.try_find("dialog").is_none());
    })
    .unwrap();

    assert_eq!(*answers.borrow(), [1]);
    dispose(&fixture, cx);
}

/// The home workdir is where the panel starts: it does not move, and nothing
/// is put above it.
#[gpui_kit::test]
fn the_home_workdir_stays_where_the_panel_starts(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let directory = tempfile::tempdir().unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let path = directory.path().join("extra");
            std::fs::create_dir(&path).unwrap();
            let repo = Repo::plain(&path, "extra").unwrap();
            let checkout_id = repo.checkouts[0].id.clone();
            app.navigation
                .merge(navigation::OpenedDirectory { repo, checkout_id }, false);
            // The panel's first workdir is the home one.
            app.navigation.home = Some(app.navigation.repos[0].checkouts[0].id.clone());
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    let ids = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(ids.len(), 2);
    cx.update_window(fixture.handle, |_, window, cx| {
        // The home workdir is not picked up at all.
        let home = window
            .find(SharedString::from(format!("fold-repo-{}", ids[0])))
            .bounds()
            .center();
        pointer_move(window, home, None, cx);
        pointer_down(window, home, cx);
        pointer_move(window, home, Some(MouseButton::Left), cx);
        assert!(fixture.view.read(cx).interaction.sidebar_drag.is_none());
        pointer_up(window, home, cx);
        // And the other workdir is not put above it.
        let other = window
            .find(SharedString::from(format!("fold-repo-{}", ids[1])))
            .bounds()
            .center();
        let target = window
            .find(SharedString::from(format!("fold-repo-{}", ids[0])))
            .bounds();
        let to = gpui_kit::point(target.center().x, target.top() + px(3.));
        pointer_move(window, other, None, cx);
        pointer_down(window, other, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        pointer_up(window, to, cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        let order = app
            .navigation
            .repos
            .iter()
            .map(|repo| repo.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(order, vec![ids[0].clone(), ids[1].clone()]);
        assert_eq!(app.navigation.home_index(), Some(0));
    });
    dispose(&fixture, cx);
}

/// A window over one real Git repository, with no terminals of its own.
/// Named with a leading underscore because it exists to be dropped: the
/// worktree lives inside it and the row is read from the window, not the disk.
pub(super) struct GitFixture {
    _directory: TempDir,
    pub(super) handle: AnyWindowHandle,
    pub(super) view: Entity<TerminalWindow>,
    pub(super) root: PathBuf,
    pub(super) repo_id: String,
    pub(super) checkout: String,
}

pub(super) fn open_git(cx: &mut TestAppContext) -> GitFixture {
    open_git_with(cx, |_| {})
}

/// A window over one real Git repository, whose navigation is edited before
/// the window is drawn.
///
/// The panels are laid out the first time they are drawn, and they take the
/// size the navigation holds at that moment, so a test about a size the
/// workspace file kept has to set it before the window opens rather than
/// after.
pub(super) fn open_git_with(
    cx: &mut TestAppContext,
    edit: impl FnOnce(&mut Navigation) + 'static,
) -> GitFixture {
    let directory = tempfile::tempdir().unwrap();
    let root = git_repository(directory.path());
    let opened = navigation::open_directory(&root).unwrap();
    let repo_id = opened.repo.id.clone();
    let checkout = opened.checkout_id.clone();
    let (handle, view) = open_over_with(opened, cx, edit);
    GitFixture {
        _directory: directory,
        handle,
        view,
        root,
        repo_id,
        checkout,
    }
}

/// A window over one opened directory, with no terminals of its own.
fn open_over(
    opened: navigation::OpenedDirectory,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<TerminalWindow>) {
    open_over_with(opened, cx, |_| {})
}

/// The same window, with its navigation edited before the window is drawn.
fn open_over_with(
    opened: navigation::OpenedDirectory,
    cx: &mut TestAppContext,
    edit: impl FnOnce(&mut Navigation) + 'static,
) -> (AnyWindowHandle, Entity<TerminalWindow>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        load_fonts(cx);
        crate::theme::install(cx);
        // A card slides into place when it opens, and a click that lands while
        // it moves is a click on nothing: the tests draw the frame as it is.
        cx.set_reduce_motion(true);
    });
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            window_bounds(WindowGeometry::default(), cx),
            cx,
            move |_window, cx| {
                cx.new(|cx| {
                    let mut app =
                        TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
                    app.navigation.merge(opened, true);
                    edit(&mut app.navigation);
                    app
                })
            },
        )
    });
    let (handle, view) = crate::test_window::finish(cx, task).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    (handle, view)
}

pub(super) fn close(fixture: &GitFixture, cx: &mut TestAppContext) {
    cx.update_window(fixture.handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// A second window over the same checkout.
///
/// Two windows of one application share one picture cache, so a test about a
/// picture two documents are showing needs two windows and not two documents:
/// the pane of a window shows one thing at a time.
///
/// The application is already initialized by the first window, so this one
/// only opens the window.
pub(super) fn open_second_window(
    fixture: &GitFixture,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<TerminalWindow>) {
    let opened = navigation::open_directory(&fixture.root).unwrap();
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            window_bounds(WindowGeometry::default(), cx),
            cx,
            move |_window, cx| {
                cx.new(|cx| {
                    let mut app =
                        TerminalWindow::empty(Arc::new(TerminalBackend::default()), true, cx);
                    app.navigation.merge(opened, true);
                    app
                })
            },
        )
    });
    let (handle, view) = crate::test_window::finish(cx, task).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    (handle, view)
}

/// Close a window that is not the fixture's.
pub(super) fn close_window(
    handle: AnyWindowHandle,
    view: &Entity<TerminalWindow>,
    cx: &mut TestAppContext,
) {
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    view.update(cx, |app, _| app.terminals_state.owner.stop());
}

pub(super) fn add_worktree(fixture: &GitFixture, cx: &mut TestAppContext) -> (String, PathBuf) {
    let repo = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .find(|repo| repo.id == fixture.repo_id)
            .unwrap()
            .clone()
    });
    let opened = navigation::create_worktree(&repo, "task", "feature/task", "").unwrap();
    let checkout = opened
        .repo
        .checkouts
        .iter()
        .find(|checkout| checkout.id == opened.checkout_id)
        .unwrap();
    let id = checkout.id.clone();
    let path = PathBuf::from(&checkout.path);
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    (id, path)
}

#[gpui_kit::test]
async fn archiving_keeps_worktree_files_and_git_registration(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    let saved_file = path.join("keep me.txt");
    std::fs::write(&saved_file, "archive keeps files").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover(SharedString::from(format!("select-checkout-{id}")), cx);
        window.render_frame(cx);
        window.click(SharedString::from(format!("worktree-actions-{id}")), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| draft.info.is_some())
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find("worktree-archive");
        window.click("worktree-archive", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).navigation.archived.contains(&id)
    })
    .await;

    assert!(path.is_dir());
    assert_eq!(
        std::fs::read_to_string(saved_file).unwrap(),
        "archive keeps files"
    );
    run_git(
        &fixture.root,
        &["show-ref", "--verify", "--quiet", "refs/heads/feature/task"],
    );
    let listed = Command::new("git")
        .current_dir(&fixture.root)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    assert!(listed.status.success());
    assert!(String::from_utf8_lossy(&listed.stdout).contains(path.to_str().unwrap()));
    close(&fixture, cx);
}

/// The removal dialog reads its buttons as Delete, Cancel, Archive.
///
/// The destructive action comes first and stands apart from the two that
/// leave the checkout alone: it is the one button there that cannot be taken
/// back, so it is read before them rather than after them.
#[gpui_kit::test]
async fn the_destructive_action_comes_first_in_the_removal_dialog(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, _) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_removal_dialog(&fixture.repo_id, &id, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| draft.info.is_some())
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let delete = window.find("worktree-delete").bounds();
        let cancel = window.find("worktree-removal-cancel").bounds();
        let archive = window.find("worktree-archive").bounds();
        assert!(
            delete.left() < cancel.left() && cancel.left() < archive.left(),
            "the removal dialog reads Delete, Cancel, Archive, and it reads them \
             at {}px, {}px and {}px",
            delete.left().as_f32(),
            cancel.left().as_f32(),
            archive.left().as_f32()
        );
        let gap = cancel.left().as_f32() - delete.right().as_f32();
        assert!(
            gap >= 16.,
            "the destructive action stands apart from the others, but the gap \
             between them is {gap}px"
        );

        // Stress the preview without issuing either mutation. A fresh detached
        // HEAD must not borrow the old branch from the navigation snapshot.
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        let error = "Git could not remove the selected checkout.\n".repeat(24);
        fixture.view.update(cx, |app, cx| {
            let draft = app.dialogs.worktree_removal.as_mut().unwrap();
            let info = draft.info.as_mut().unwrap();
            info.branch = None;
            info.unmerged_commits = 4;
            info.dirty_files = (0..12).map(|n| format!("src/{n}/unsaved.rs")).collect();
            info.submodules = vec!["nested/module".into(); 32];
            draft.error = Some(error.clone());
            cx.notify();
        });
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("worktree-removal-branch").label(),
            Some("detached HEAD")
        );
        assert!(window.try_find("worktree-delete-branch").is_none());
        assert_eq!(window.find("worktree-delete").disabled(), Some(true));
        let action = window.find("worktree-delete").bounds();
        let message = window.find("worktree-error");
        assert_eq!(message.label(), Some(error.as_str()));
        assert!(message.visible() && message.bounds().bottom() <= action.top());
        assert!(action.bottom() <= window.viewport_size().height);
        window.scroll(
            "worktree-removal-path",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1500.))),
            cx,
        );
        window.render_frame(cx);
        assert!(window.find("worktree-confirm-unmerged").visible());
        assert_eq!(window.find("worktree-delete").bounds(), action);
        assert!(window.find("worktree-error").visible());
        fixture.view.update(cx, |app, cx| {
            app.dialogs.worktree_removal.as_mut().unwrap().busy = true;
            cx.notify();
        });
        window.render_frame(cx);
        for id in [
            "worktree-delete",
            "worktree-removal-cancel",
            "worktree-archive",
        ] {
            assert_eq!(window.find(id).disabled(), Some(true), "{id}");
        }
        window.press("escape", cx);
        assert!(
            fixture
                .view
                .read(cx)
                .dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .busy
        );
        fixture.view.update(cx, |app, cx| {
            app.dialogs.worktree_removal.as_mut().unwrap().busy = false;
            cx.notify();
        });
        window.render_frame(cx);
        window.click("worktree-removal-cancel", cx);
        assert!(fixture.view.read(cx).dialogs.worktree_removal.is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn stale_diff_totals_require_the_same_revision_and_checkout_membership(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| {
        let id = fixture.checkout.clone();
        let path = app.navigation.checkout(&id).unwrap().path.clone();
        let stale_revision = app.membership_revision;
        app.membership_revision += 1;
        app.apply_diff_totals(
            stale_revision,
            navigation::DiffOrigin::DefaultBranch,
            vec![(
                id.clone(),
                path.clone(),
                Ok(DiffTotals {
                    additions: 9,
                    deletions: 3,
                }),
            )],
            cx,
        );
        assert!(!app.files_panel.diff_totals.contains_key(&id));

        let current_revision = app.membership_revision;
        app.apply_diff_totals(
            current_revision,
            navigation::DiffOrigin::DefaultBranch,
            vec![(
                id.clone(),
                path.clone(),
                Ok(DiffTotals {
                    additions: 4,
                    deletions: 1,
                }),
            )],
            cx,
        );
        assert_eq!(app.files_panel.diff_totals[&id].additions, 4);
        app.files_panel.diff_totals.remove(&id);
        app.navigation.repos[0]
            .checkouts
            .retain(|checkout| checkout.id != id);
        app.apply_diff_totals(
            current_revision,
            navigation::DiffOrigin::DefaultBranch,
            vec![(id.clone(), path, Ok(DiffTotals::default()))],
            cx,
        );
        assert!(!app.files_panel.diff_totals.contains_key(&id));
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
fn late_worktree_defaults_cannot_update_a_reopened_dialog(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx);
            let stale_request = app.dialogs.worktree.as_ref().unwrap().request_id;
            close_worktree_dialog(app, cx);
            app.open_worktree_dialog(&fixture.repo_id, window, cx);
            let current_request = app.dialogs.worktree.as_ref().unwrap().request_id;
            assert_ne!(stale_request, current_request);

            app.apply_worktree_defaults(
                &fixture.repo_id,
                stale_request,
                Err("late response".into()),
                window,
                cx,
            );
            let draft = app.dialogs.worktree.as_ref().unwrap();
            assert_eq!(draft.request_id, current_request);
            assert!(draft.error.is_none());
            assert!(draft.base.read(cx).value().is_empty());
            close_worktree_dialog(app, cx);
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn archive_does_not_wait_for_a_git_removal_preview(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.dialogs.worktree_removal = Some(WorktreeRemovalDraft {
                request_id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
                repo_id: fixture.repo_id.clone(),
                checkout_id: id.clone(),
                info: None,
                loading: true,
                busy: false,
                dirty_confirmed: false,
                unmerged_confirmed: false,
                delete_branch: false,
                error: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        window.find("worktree-archive");
        window.click("worktree-archive", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).navigation.archived.contains(&id)
    })
    .await;
    assert!(path.is_dir());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn detached_worktree_delete_requires_acknowledging_unreferenced_commits(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let path = fixture._directory.path().join("detached");
    run_git(
        &fixture.root,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            path.to_str().unwrap(),
            "HEAD",
        ],
    );
    std::fs::write(path.join("detached.txt"), "detached commit").unwrap();
    run_git(&path, &["add", "detached.txt"]);
    run_git(
        &path,
        &[
            "-c",
            "user.email=muster@example.test",
            "-c",
            "user.name=Muster",
            "commit",
            "--quiet",
            "-m",
            "detached-only commit",
        ],
    );
    let opened = navigation::open_directory(&path).unwrap();
    let id = opened.checkout_id.clone();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_removal_dialog(&fixture.repo_id, &id, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| {
                draft
                    .info
                    .as_ref()
                    .is_some_and(|info| info.branch.is_none() && info.unmerged_commits == 1)
            })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .unmerged_confirmed
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree_delete(window, cx));
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app
            .dialogs
            .worktree_removal
            .as_ref()
            .unwrap()
            .error
            .is_some());
    });
    assert!(path.is_dir());

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find("worktree-confirm-unmerged");
        window.click("worktree-confirm-unmerged", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| draft.unmerged_confirmed)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("worktree-delete", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        let app = fixture.view.read(cx);
        app.dialogs.worktree_removal.is_none() && app.navigation.checkout(&id).is_none()
    })
    .await;
    assert!(!path.exists());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn dirty_worktree_delete_needs_ack_and_preserves_branch_by_default(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    run_git(
        &path,
        &[
            "-c",
            "user.email=muster@example.test",
            "-c",
            "user.name=Muster",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "unmerged worktree commit",
        ],
    );
    std::fs::write(path.join("uncommitted file.txt"), "unsaved").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover(SharedString::from(format!("select-checkout-{id}")), cx);
        window.render_frame(cx);
        window.click(SharedString::from(format!("worktree-actions-{id}")), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| {
                draft.info.as_ref().is_some_and(|info| {
                    info.dirty_files
                        .iter()
                        .any(|file| file == "uncommitted file.txt")
                        && info.unmerged_commits == 1
                })
            })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        let draft = app.dialogs.worktree_removal.as_ref().unwrap();
        assert!(!draft.dirty_confirmed);
        assert!(!draft.delete_branch);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("worktree-delete-branch", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.dialogs.worktree_removal.as_ref().unwrap().delete_branch);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-delete-branch", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.dialogs.worktree_removal.as_ref().unwrap().delete_branch);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find("worktree-confirm-dirty");
        window.find("worktree-delete-branch");
        window.find("worktree-delete");
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree_delete(window, cx));
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app
            .dialogs
            .worktree_removal
            .as_ref()
            .unwrap()
            .error
            .is_some());
    });
    assert!(path.is_dir(), "an unconfirmed delete removed the checkout");

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-confirm-dirty", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .dirty_confirmed
        );
    });
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("worktree-confirm-dirty").checked(), Some(true));
        window.click("worktree-delete", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        let app = fixture.view.read(cx);
        app.dialogs.worktree_removal.is_none() && app.navigation.checkout(&id).is_none()
    })
    .await;
    assert!(!path.exists());
    run_git(
        &fixture.root,
        &["show-ref", "--verify", "--quiet", "refs/heads/feature/task"],
    );
    close(&fixture, cx);
}

/// A worktree that holds a submodule can be deleted.
///
/// Git keeps a linked worktree's submodule clone in that worktree's own Git
/// directory and refuses to remove the worktree while it is there, even with
/// nothing uncommitted in it. The dialog names what the worktree holds, and
/// the deletion goes through.
#[gpui_kit::test]
async fn a_worktree_holding_a_submodule_is_deleted(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // A repository of its own, so the submodule is a real clone Git keeps.
    let source = fixture._directory.path().join("source");
    std::fs::create_dir(&source).unwrap();
    run_git(&source, &["init", "--quiet", "--initial-branch=main"]);
    run_git(
        &source,
        &[
            "-c",
            "user.email=muster@example.test",
            "-c",
            "user.name=Muster",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "first",
        ],
    );
    run_git(
        &fixture.root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            source.to_str().unwrap(),
            "skills",
        ],
    );
    run_git(
        &fixture.root,
        &[
            "-c",
            "user.email=muster@example.test",
            "-c",
            "user.name=Muster",
            "commit",
            "--quiet",
            "-m",
            "add submodule",
        ],
    );
    let (id, path) = add_worktree(&fixture, cx);
    // The clone belongs to this worktree, in this worktree's Git directory.
    run_git(
        &path,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
            "--quiet",
        ],
    );

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_removal_dialog(&fixture.repo_id, &id, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| {
                draft
                    .info
                    .as_ref()
                    .is_some_and(|info| info.submodules == vec!["skills".to_owned()])
            })
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("worktree-submodules").visible(),
            "the dialog says the worktree holds a submodule"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("worktree-delete", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        let app = fixture.view.read(cx);
        app.dialogs.worktree_removal.is_none() && app.navigation.checkout(&id).is_none()
    })
    .await;
    assert!(!path.exists(), "the worktree that held a submodule is gone");
    close(&fixture, cx);
}

fn removal_attempt(
    app: &mut TerminalWindow,
    repo_id: &str,
    id: &str,
    cx: &mut Context<TerminalWindow>,
) -> RemovalCheck {
    app.dialogs.worktree_removal = Some(WorktreeRemovalDraft {
        request_id: 100,
        repo_id: repo_id.into(),
        checkout_id: id.into(),
        info: None,
        loading: false,
        busy: false,
        dirty_confirmed: false,
        unmerged_confirmed: false,
        delete_branch: false,
        error: None,
    });
    app.reserve_worktree_removal(id, 100, cx).unwrap()
}

#[gpui_kit::test]
fn removal_reserves_and_rechecks_pending_navigation_pi_and_identity(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let check = removal_attempt(app, &fixture.repo_id, &id, cx);
            assert!(app.interaction.removing_checkouts.contains(&id));
            app.request_terminal(&id, window, cx);
            assert!(!app
                .navigation
                .pending
                .values()
                .any(|checkout| checkout == &id));
            // A pending request can predate the reservation.
            app.navigation
                .pending
                .insert("earlier-shell".into(), id.clone());
            app.archive_worktree(check, cx);
            assert!(!app.navigation.archived.contains(&id));
            assert!(!app.interaction.removing_checkouts.contains(&id));
            assert!(app
                .dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("pending"));
            app.navigation.pending.clear();

            let check = removal_attempt(app, &fixture.repo_id, &id, cx);
            app.navigation.home = Some(id.clone());
            app.archive_worktree(check, cx);
            assert!(!app.navigation.archived.contains(&id));
            app.navigation.home = None;

            let check = removal_attempt(app, &fixture.repo_id, &id, cx);
            let program = fixture._directory.path().join("pi");
            std::os::unix::fs::symlink("/bin/sh", &program).unwrap();
            let backend = std::sync::Arc::clone(app.terminals_state.owner.backend());
            backend
                .spawn(
                    "pi-started-during-check".into(),
                    crate::pty::SpawnOptions {
                        program,
                        args: vec!["-c".into(), "exec sleep 30".into()],
                        cwd: path.clone(),
                        cols: 80,
                        rows: 24,
                        env: vec![],
                        reader_end: None,
                    },
                    Box::new(|_| Ok(())),
                )
                .unwrap();
            assert!(app.checkout_has_running_pi(&id));
            app.archive_worktree(check, cx);
            assert!(!app.navigation.archived.contains(&id));
            assert!(app
                .dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("Pi"));
            backend.close("pi-started-during-check").unwrap();

            let check = removal_attempt(app, &fixture.repo_id, &id, cx);
            let displaced = path.with_extension("original");
            std::fs::rename(&path, &displaced).unwrap();
            std::fs::create_dir(&path).unwrap();
            app.archive_worktree(check, cx);
            assert!(!app.navigation.archived.contains(&id));
            assert!(!app.interaction.removing_checkouts.contains(&id));
            std::fs::remove_dir(&path).unwrap();
            std::fs::rename(&displaced, &path).unwrap();
        });
    })
    .unwrap();
    assert!(path.join(".git").exists());
    close(&fixture, cx);
}

#[gpui_kit::test]
fn delete_rechecks_activity_after_reservation(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app
                .navigation
                .repos
                .iter()
                .find(|repo| repo.id == fixture.repo_id)
                .unwrap()
                .clone();
            let checkout = app.navigation.checkout(&id).unwrap().clone();
            let info = navigation::worktree_removal_info(&repo, &checkout).unwrap();
            let confirmation = muster_core::navigation::WorktreeRemovalConfirmation {
                checkout_id: info.checkout_id,
                path: info.path,
                branch: info.branch,
                head: info.head,
                dirty_files: info.dirty_files,
                submodules: info.submodules,
                default_ref: info.default_ref,
                unmerged_commits: info.unmerged_commits,
                confirm_dirty: false,
                confirm_unmerged: false,
                delete_branch: false,
            };
            let check = removal_attempt(app, &fixture.repo_id, &id, cx);
            app.navigation
                .pending
                .insert("started-before-reservation".into(), id.clone());
            app.remove_worktree_now(repo, checkout, confirmation, check, window, cx);
            assert!(app.navigation.checkout(&id).is_some());
            assert!(!app.interaction.removing_checkouts.contains(&id));
            assert!(app
                .dialogs
                .worktree_removal
                .as_ref()
                .unwrap()
                .error
                .is_some());
            app.navigation.pending.clear();
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        path.join(".git").exists(),
        "Git deletion must never start after failed revalidation"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn pending_terminal_creation_blocks_archive_and_delete(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (id, path) = add_worktree(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation
                .pending
                .insert("pending-shell".into(), id.clone());
            app.open_worktree_removal_dialog(&fixture.repo_id, &id, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| draft.info.is_some())
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree_delete(window, cx));
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree_archive(cx));
        fixture.view.update(cx, |app, cx| {
            app.navigation.pending.remove("pending-shell");
            app.navigation
                .repos
                .iter_mut()
                .flat_map(|repo| &mut repo.checkouts)
                .find(|checkout| checkout.id == id)
                .unwrap()
                .sessions
                .push(Session {
                    id: "active-terminal".into(),
                    checkout_id: id.clone(),
                    name: "sh".into(),
                    created_at: "test".into(),
                    session_type: SessionType::Shell,
                    status: SavedSessionStatus::Active,
                });
            app.submit_worktree_delete(window, cx);
            app.submit_worktree_archive(cx);
            assert!(app.interaction.removing_checkouts.insert(id.clone()));
            app.request_terminal(&id, window, cx);
            assert!(app
                .navigation
                .pending
                .values()
                .all(|pending| pending != &id));
        });
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.checkout(&id).is_some());
        assert!(!app.navigation.archived.contains(&id));
        assert!(app
            .dialogs
            .worktree_removal
            .as_ref()
            .unwrap()
            .error
            .is_some());
    });
    assert!(path.is_dir());
    close(&fixture, cx);
}

#[gpui_kit::test]
fn an_owned_terminal_blocks_lifecycle_even_if_its_sidebar_session_is_stale(
    cx: &mut TestAppContext,
) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, _| {
        app.navigation
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == fixture.checkout)
            .unwrap()
            .sessions
            .clear();
        assert!(app.checkout_has_terminal_activity(&fixture.checkout));
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn worktree_preview_follows_the_task_after_a_manual_branch_edit(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree
            .as_ref()
            .is_some_and(|draft| !draft.loading_defaults)
    })
    .await;
    let (branch, task) = fixture.view.read_with(cx, |app, _| {
        let draft = app.dialogs.worktree.as_ref().unwrap();
        (draft.branch.clone(), draft.task.clone())
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        branch.update(cx, |input, cx| input.set_value("fix/keep-this", window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    for (typed, expected) in [
        ("..", "worktree name must contain a letter or number"),
        ("menu/scroll", ".worktrees/menu-scroll"),
    ] {
        cx.update_window(fixture.handle, |_, window, cx| {
            task.update(cx, |input, cx| input.set_value(typed, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window
                .find("worktree-destination")
                .label()
                .unwrap()
                .ends_with(expected));
            assert_eq!(branch.read(cx).value(), "fix/keep-this");
            if typed == ".." {
                assert_eq!(window.find("worktree-create").disabled(), Some(true));
            }
        })
        .unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        let root = format!("/fixtures/{}studio", "very-long-path/".repeat(24));
        let error = "The branch already exists. Choose another branch.\n".repeat(24);
        fixture.view.update(cx, |app, cx| {
            let repo = app
                .navigation
                .repos
                .iter_mut()
                .find(|repo| repo.id == fixture.repo_id)
                .unwrap();
            repo.name = "Studio".into();
            repo.root.clone_from(&root);
            let draft = app.dialogs.worktree.as_mut().unwrap();
            draft.location = Some(PathBuf::from(&root).join(".worktrees"));
            draft.error = Some(error.clone());
            cx.notify();
        });
        window.render_frame(cx);
        window.render_frame(cx);
        let name = window.find("worktree-repo");
        let path = window.find("worktree-root");
        assert_eq!(name.label(), Some("Studio"));
        assert_eq!(path.label(), Some(root.as_str()));
        assert!(name.bounds().right() < path.bounds().left());
        let task = window.find("worktree-task").bounds();
        let branch_field = window.find("worktree-branch").bounds();
        let base = window.find("worktree-base").bounds();
        assert_eq!(task.left(), branch_field.left());
        assert_eq!(task.right(), base.right());
        assert!(path.bounds().bottom() < task.top());
        assert!(task.bottom() < branch_field.top() && branch_field.bottom() < base.top());
        let destination = window.find("worktree-destination");
        let expected = format!("{root}/.worktrees/menu-scroll");
        assert_eq!(destination.label(), Some(expected.as_str()));
        assert!(destination.visible() && destination.bounds().top() > base.bottom());
        assert!(destination.bounds().right() <= base.right());
        let message = window.find("worktree-error");
        assert_eq!(message.label(), Some(error.as_str()));
        let create = window.find("worktree-create").bounds();
        assert!(message.visible() && message.bounds().bottom() <= create.top());
        assert!(create.bottom() <= window.viewport_size().height);
        assert_eq!(branch.read(cx).value(), "fix/keep-this");
        fixture.view.update(cx, |app, cx| {
            app.dialogs.worktree.as_mut().unwrap().busy = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find("worktree-cancel").disabled(), Some(true));
        assert_eq!(window.find("worktree-create").disabled(), Some(true));
        window.press("escape", cx);
        assert!(
            fixture
                .view
                .read(cx)
                .dialogs
                .worktree
                .as_ref()
                .unwrap()
                .busy
        );
        fixture.view.update(cx, |app, cx| {
            app.dialogs.worktree.as_mut().unwrap().busy = false;
            cx.notify();
        });
        window.render_frame(cx);
        window.click("worktree-cancel", cx);
        assert!(fixture.view.read(cx).dialogs.worktree.is_none());
    })
    .unwrap();
    assert!(!fixture.root.join(".worktrees/menu-scroll").exists());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_worktree_is_created_from_the_dialog_and_a_shell_opens_in_it(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx)
        });
    })
    .unwrap();
    // The dialog's own answer from Git has to arrive before it can be created.
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree
            .as_ref()
            .is_some_and(|draft| draft.location.is_some() && draft.base.read(cx).value() == "main")
    })
    .await;
    fixture.view.read_with(cx, |app, cx| {
        let draft = app.dialogs.worktree.as_ref().expect("the dialog is open");
        assert_eq!(draft.base.read(cx).value(), "main");
        assert_eq!(draft.task.read(cx).value(), "new-task");
        assert_eq!(draft.branch.read(cx).value(), "feature/new-task");
    });
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.update_window(fixture.handle, |_, window, _| {
        window.find("worktree-create");
        window.find("worktree-cancel");
    })
    .unwrap();

    // Typing a task name carries into the branch that is still only a suggestion.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("checkout flow", cx)
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        let draft = app.dialogs.worktree.as_ref().unwrap();
        assert_eq!(draft.branch.read(cx).value(), "feature/checkout-flow");
        assert!(!draft.branch_edited);
    });

    let preview = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let path = window
                .find("worktree-destination")
                .label()
                .unwrap()
                .to_owned();
            assert!(path.ends_with(".worktrees/checkout flow"));
            window.click("worktree-create", cx);
            path
        })
        .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        let app = fixture.view.read(cx);
        app.dialogs.worktree.is_none() && app.terminals_state.terminals.len() == 1
    })
    .await;

    let worktree = fixture.view.read_with(cx, |app, _| {
        let checkout = app
            .navigation
            .repos
            .iter()
            .flat_map(|repo| repo.checkouts.iter())
            .find(|checkout| checkout.branch.as_deref() == Some("feature/checkout-flow"))
            .expect("the new worktree has a row");
        PathBuf::from(&checkout.path)
    });
    assert_eq!(worktree, PathBuf::from(preview));
    assert_eq!(
        worktree.parent().and_then(|parent| parent.file_name()),
        fixture
            .root
            .canonicalize()
            .unwrap()
            .join(".worktrees")
            .file_name(),
        "the worktree did not land under its repository's .worktrees"
    );
    assert!(
        worktree.is_dir(),
        "Git did not create the worktree directory"
    );
    assert!(worktree.join(".git").exists());
    fixture.view.read_with(cx, |app, _| {
        let checkout = app
            .navigation
            .repos
            .iter()
            .flat_map(|repo| repo.checkouts.iter())
            .find(|checkout| checkout.branch.as_deref() == Some("feature/checkout-flow"))
            .expect("the new worktree has a row");
        assert_eq!(
            checkout.sessions.len(),
            1,
            "the shell opened in the worktree"
        );
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(checkout.id.as_str())
        );
        assert_ne!(checkout.id, fixture.checkout);
    });
    assert_eq!(
        worktree.parent().and_then(|parent| parent.file_name()),
        fixture
            .root
            .canonicalize()
            .unwrap()
            .join(".worktrees")
            .file_name(),
        "the worktree did not land under its repository's .worktrees"
    );
    assert!(
        worktree.is_dir(),
        "Git did not create the worktree directory"
    );
    assert!(worktree.join(".git").exists());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn creating_a_worktree_is_allowed_while_another_checkout_is_missing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let missing_path = fixture._directory.path().join("missing-worktree");
    run_git(
        &fixture.root,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "stale",
            missing_path.to_str().unwrap(),
        ],
    );
    let missing_path = missing_path.canonicalize().unwrap();
    std::fs::remove_dir_all(&missing_path).unwrap();
    let opened = navigation::open_directory(&fixture.root).unwrap();
    let missing = opened
        .repo
        .checkouts
        .iter()
        .find(|checkout| checkout.path == missing_path.to_str().unwrap())
        .expect("Git still lists the unavailable worktree");
    assert!(missing.is_missing);
    let missing_id = missing.id.clone();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx)
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read_with(cx, |app, cx| {
            app.dialogs
                .worktree
                .as_ref()
                .is_some_and(|draft| draft.base.read(cx).value() == "main")
        })
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree(window, cx));
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        fixture.view.read(cx).navigation.repos.iter().any(|repo| {
            repo.checkouts
                .iter()
                .any(|checkout| checkout.branch.as_deref() == Some("feature/new-task"))
        })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(app.dialogs.worktree.is_none());
        assert!(app.navigation.checkout(&missing_id).unwrap().is_missing);
    });
    assert!(fixture.root.join(".worktrees/new-task").is_dir());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_missing_default_branch_keeps_manual_base_creation_available(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    run_git(&fixture.root, &["branch", "-m", "trunk"]);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx)
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read_with(cx, |app, _| {
            app.dialogs.worktree.as_ref().is_some_and(|draft| {
                draft.location.is_some()
                    && draft
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains("default branch"))
            })
        })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        let draft = app.dialogs.worktree.as_ref().unwrap();
        assert_eq!(
            draft.location.as_deref(),
            Some(
                fixture
                    .root
                    .canonicalize()
                    .unwrap()
                    .join(".worktrees")
                    .as_path()
            )
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let base = app.dialogs.worktree.as_ref().unwrap().base.clone();
            base.update(cx, |input, cx| input.set_value("trunk", window, cx));
            app.submit_worktree(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        fixture.view.read(cx).navigation.repos.iter().any(|repo| {
            repo.checkouts
                .iter()
                .any(|checkout| checkout.branch.as_deref() == Some("feature/new-task"))
        })
    })
    .await;
    assert!(fixture.root.join(".worktrees/new-task").is_dir());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_worktree_with_nothing_to_start_from_is_refused_before_git_is_asked(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.open_worktree_dialog(&fixture.repo_id, window, cx)
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .worktree
            .as_ref()
            .is_some_and(|draft| draft.location.is_some() && draft.base.read(cx).value() == "main")
    })
    .await;

    // A person clears the base because Git named the wrong one.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let base = app.dialogs.worktree.as_ref().unwrap().base.clone();
            base.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        });
        window.render_frame(cx);
        window.find("worktree-create");
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.submit_worktree(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        let draft = app
            .dialogs
            .worktree
            .as_ref()
            .expect("the dialog refused to close");
        assert!(!draft.busy);
        assert!(draft.error.is_some(), "a refused creation needs a reason");
    });
    assert!(
        !fixture.root.join(".worktrees").exists(),
        "Git was asked before the dialog had an answer"
    );

    // Escape gives up on a dialog that has not touched Git yet.
    cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.dialogs.worktree.is_none()));
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_worktree_removed_by_git_keeps_its_terminal_accessible_until_closed(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let start_idle_terminal = |checkout, cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let mut request = app.prepare_terminal(checkout, cx).unwrap();
                // Keep a real PTY open without login hooks or Git-aware prompts
                // that could write to Git's metadata during external removal.
                request.program = Some(PathBuf::from("/bin/sh"));
                request.args = Some(vec!["-c".into(), "IFS= read -r line".into()]);
                app.start_terminal(request, window, cx);
            });
        })
        .unwrap();
    };
    start_idle_terminal(fixture.checkout.as_str(), cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).navigation.active_session.is_some()
    })
    .await;
    let other = fixture
        .view
        .read_with(cx, |app, _| app.navigation.active_session.clone().unwrap());
    let (id, path) = add_worktree(&fixture, cx);
    start_idle_terminal(id.as_str(), cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .checkout(&id)
            .is_some_and(|checkout| !checkout.sessions.is_empty())
    })
    .await;
    let (terminal_id, terminal_view) = fixture.view.read_with(cx, |app, _| {
        let terminal_id = app.navigation.checkout(&id).unwrap().sessions[0].id.clone();
        assert_eq!(app.navigation.active_session.as_ref(), Some(&terminal_id));
        let terminal_view = app.terminals_state.terminals[&terminal_id].view.entity_id();
        (terminal_id, terminal_view)
    });

    run_git(
        &fixture.root,
        &["worktree", "remove", path.to_str().unwrap()],
    );
    let refreshed = navigation::open_directory(&fixture.root).unwrap();
    assert!(!refreshed
        .repo
        .checkouts
        .iter()
        .any(|checkout| checkout.id == id));
    fixture.view.update(cx, |app, cx| {
        app.navigation.merge(refreshed, false);
        assert!(app.navigation.checkout(&id).unwrap().is_missing);
        assert!(!app.navigation.select_checkout(&id));
        cx.notify();
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(format!("new-terminal-{id}")).is_none());
        window.click(format!("select-session-{other}"), cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(app.navigation.active_session.as_ref(), Some(&other));
        });
        window.click(format!("select-session-{terminal_id}"), cx);
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(app.navigation.active_checkout.as_ref(), Some(&id));
            assert_eq!(app.navigation.active_session.as_ref(), Some(&terminal_id));
            assert_eq!(app.terminal().unwrap().entity_id(), terminal_view);
        });
        window.hover(format!("select-session-{terminal_id}"), cx);
        window.click(format!("close-session-{terminal_id}"), cx);
    })
    .unwrap();
    if confirmation_open(fixture.handle, cx) {
        answer_confirmation(fixture.handle, "Close terminal", cx);
    }
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture
            .view
            .read(cx)
            .terminals_state
            .terminals
            .contains_key(&terminal_id)
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(format!("fold-checkout-{id}"), cx);
        window.click(format!("dismiss-missing-{id}"), cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Remove checkout", cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(format!("fold-checkout-{id}")).is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn dismissed_missing_worktrees_stay_hidden_and_only_available_worktrees_restore(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let missing_path = fixture._directory.path().join("missing-worktree");
    let other_path = fixture._directory.path().join("other-missing-worktree");
    let available_path = fixture._directory.path().join("available-worktree");
    for (branch, path) in [
        ("stale", &missing_path),
        ("other-stale", &other_path),
        ("available", &available_path),
    ] {
        run_git(
            &fixture.root,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                branch,
                path.to_str().unwrap(),
            ],
        );
    }
    let missing_path = missing_path.canonicalize().unwrap();
    let other_path = other_path.canonicalize().unwrap();
    std::fs::remove_dir_all(&missing_path).unwrap();
    std::fs::remove_dir_all(&other_path).unwrap();

    let opened = navigation::open_directory(&fixture.root).unwrap();
    let checkout_at = |path: &Path| {
        opened
            .repo
            .checkouts
            .iter()
            .find(|checkout| checkout.path == path.to_str().unwrap())
            .expect("Git still lists the missing worktree")
            .clone()
    };
    let missing_id = checkout_at(&missing_path).id.clone();
    let other_id = checkout_at(&other_path).id.clone();
    let available_id = checkout_at(&available_path.canonicalize().unwrap())
        .id
        .clone();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    let state_path = fixture._directory.path().join("native-workspace.json");
    fixture.view.update(cx, |app, _| {
        app.terminals_state
            .owner
            .install_writer(Some(StateWriter::new(state_path.clone()).unwrap()));
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover(
            SharedString::from(format!("fold-checkout-{missing_id}")),
            cx,
        );
        window.render_frame(cx);
        let action = SharedString::from(format!("dismiss-missing-{missing_id}"));
        window.find(action.clone());
        window.click(action, cx);
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert!(!fixture
        .view
        .read_with(cx, |app, _| app.navigation.archived.contains(&missing_id)));

    // A pending terminal that arrives during confirmation must prevent hiding the row.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(format!("fold-checkout-{missing_id}"), cx);
        window.render_frame(cx);
        window.click(format!("dismiss-missing-{missing_id}"), cx);
        fixture.view.update(cx, |app, _| {
            app.navigation
                .pending
                .insert("pending".into(), missing_id.clone());
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Remove checkout", cx);
    cx.run_until_parked();
    fixture.view.update(cx, |app, _| {
        assert!(!app.navigation.archived.contains(&missing_id));
        assert!(app
            .interaction
            .toasts
            .latest_error()
            .unwrap()
            .contains("terminal sessions"));
        app.navigation.pending.clear();
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(format!("fold-checkout-{missing_id}"), cx);
        window.render_frame(cx);
        window.click(format!("dismiss-missing-{missing_id}"), cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Remove checkout", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .archived
            .contains(&missing_id)
    })
    .await;
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, _| {
        state_path.exists()
    })
    .await;

    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.checkout(&missing_id).is_some());
        assert!(app.navigation.checkout(&other_id).is_some());
        assert!(app.navigation.archived.contains(&missing_id));
        assert!(!app.navigation.archived.contains(&other_id));
        assert_eq!(
            app.navigation.persistent_state().archived_checkout_ids,
            vec![missing_id.clone()]
        );
    });
    let saved = navigation::load(&state_path).unwrap();
    assert_eq!(saved.archived_checkout_ids, vec![missing_id.clone()]);

    // A normal repository refresh retains the dismissal and both stale registrations.
    let refreshed = navigation::open_directory(&fixture.root).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.merge(refreshed, false);
        assert!(app.navigation.archived.contains(&missing_id));
        assert!(!app.navigation.archived.contains(&other_id));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover(SharedString::from(format!("fold-checkout-{other_id}")), cx);
        window.render_frame(cx);
        window.find(format!("dismiss-missing-{other_id}"));
    })
    .unwrap();
    let listed = Command::new("git")
        .current_dir(&fixture.root)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    assert!(listed.status.success());
    let registrations = String::from_utf8_lossy(&listed.stdout);
    for (path, branch) in [(&missing_path, "stale"), (&other_path, "other-stale")] {
        assert!(registrations.contains(path.to_str().unwrap()));
        assert!(registrations.contains(&format!("branch refs/heads/{branch}")));
        let reference = format!("refs/heads/{branch}");
        run_git(
            &fixture.root,
            &["show-ref", "--verify", "--quiet", &reference],
        );
    }

    // Missing rows are suppressed, not recoverable through the repository menu.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(format!("dismiss-missing-{missing_id}"))
            .is_none());
        window.hover(format!("fold-repo-{}", fixture.repo_id), cx);
        window.click(format!("actions-{}", fixture.repo_id), cx);
        for index in 0..5usize {
            assert!(!window
                .within("popup-menu")
                .try_find(index)
                .is_some_and(|item| {
                    item.label()
                        .is_some_and(|label| label.starts_with("Restore archived"))
                }));
        }
        window.press("escape", cx);
        fixture.view.update(cx, |app, cx| {
            app.restore_archived(&fixture.repo_id, window, cx);
        });
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));

    // Available archived worktrees still restore, without bringing the missing row back.
    fixture.view.update(cx, |app, _| {
        app.navigation.archive(&available_id).unwrap();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(format!("fold-repo-{}", fixture.repo_id), cx);
        window.click(format!("actions-{}", fixture.repo_id), cx);
        assert_eq!(
            window.within("popup-menu").find(1usize).label(),
            Some("Restore archived worktrees (1)")
        );
        window.press("escape", cx);
        fixture.view.update(cx, |app, cx| {
            app.restore_archived(&fixture.repo_id, window, cx)
        });
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    // Revalidate if the directory goes missing while the confirmation is open.
    fixture.view.update(cx, |app, _| {
        app.navigation
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == available_id)
            .unwrap()
            .is_missing = true;
    });
    answer_confirmation(fixture.handle, "Restore", cx);
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.navigation.archived.contains(&available_id)));
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation
                .repos
                .iter_mut()
                .flat_map(|repo| &mut repo.checkouts)
                .find(|checkout| checkout.id == available_id)
                .unwrap()
                .is_missing = false;
            app.restore_archived(&fixture.repo_id, window, cx);
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Restore", cx);
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.navigation.archived.contains(&available_id));
        assert!(app.navigation.archived.contains(&missing_id));
    });
    close(&fixture, cx);
}

#[test]
fn a_checkouts_line_slot_stays_empty_unless_git_was_asked_and_changed_something() {
    // Three states, one drawing: uncounted, counted clean and counted. The
    // first two both say nothing, because the row cannot tell a person that
    // Git was never asked, and a zero is a claim nobody measured.
    assert_eq!(TerminalWindow::line_slot(None), None);
    assert_eq!(
        TerminalWindow::line_slot(Some(&DiffTotals::default())),
        None
    );
    assert_eq!(
        TerminalWindow::line_slot(Some(&DiffTotals {
            additions: 12,
            deletions: 4,
        })),
        Some((12, 4))
    );
    assert_eq!(
        TerminalWindow::line_slot(Some(&DiffTotals {
            additions: 0,
            deletions: 7,
        })),
        Some((0, 7))
    );
}

#[test]
fn ownership_closes_only_requested_session_and_shutdown_refuses_late_spawn() {
    let backend = Arc::new(TerminalBackend::default());
    let owner = SessionOwner::new(backend.clone(), true);
    let directory = tempfile::tempdir().unwrap();
    let create = |id: &str| {
        let mut config = TerminalSessionConfig::new(
            id.into(),
            directory.path().to_owned(),
            80,
            24,
            Some(PathBuf::from("/bin/sh")),
        );
        config.args = Some(vec!["-c".into(), "sleep 30".into()]);
        config
    };
    owner.spawn(create("owner-one")).unwrap();
    owner.spawn(create("owner-two")).unwrap();
    owner.close_one("owner-one").unwrap();
    assert!(backend.status("owner-one").is_err());
    assert!(backend.status("owner-two").is_ok());
    owner.stop();
    assert!(backend.status("owner-two").is_err());
    assert!(owner.spawn(create("owner-late")).is_err());
    owner.stop();
}

#[test]
fn closing_a_terminal_racing_window_shutdown_closes_it_once() {
    let backend = Arc::new(TerminalBackend::default());
    let owner = SessionOwner::new(backend.clone(), true);
    let directory = tempfile::tempdir().unwrap();
    let mut config = TerminalSessionConfig::new(
        "owner-race".into(),
        directory.path().to_owned(),
        80,
        24,
        Some(PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-c".into(), "sleep 30".into()]);
    owner.spawn(config).unwrap();

    let barrier = Arc::new(std::sync::Barrier::new(3));
    let close_owner = owner.clone();
    let close_barrier = barrier.clone();
    let closer = std::thread::spawn(move || {
        close_barrier.wait();
        close_owner.close_one("owner-race")
    });
    let stop_owner = owner.clone();
    let stop_barrier = barrier.clone();
    let stopper = std::thread::spawn(move || {
        stop_barrier.wait();
        stop_owner.stop();
    });
    barrier.wait();

    closer.join().unwrap().unwrap();
    stopper.join().unwrap();
    assert!(backend.status("owner-race").is_err());
}

#[test]
fn shortcuts_respect_platform_and_keyboard_layout() {
    let parse = |key: &str| {
        gpui_kit::Keystroke::parse_with_os(
            key,
            if cfg!(target_os = "macos") {
                gpui_kit::OperatingSystem::Mac
            } else {
                gpui_kit::OperatingSystem::Linux
            },
        )
        .unwrap()
    };
    let prefix = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    assert_eq!(
        shortcut(&parse(&format!("{prefix}-/"))),
        Some(Shortcut::Panels)
    );
    assert_eq!(
        shortcut(&parse(&format!("{prefix}-shift-7"))),
        Some(Shortcut::Panels)
    );
    assert_eq!(
        shortcut(&parse(&format!("{prefix}-n"))),
        Some(Shortcut::Terminal)
    );
    assert_eq!(
        shortcut(&parse(&format!("{prefix}-shift-p"))),
        Some(Shortcut::CommandPalette)
    );
    // Window capture runs before the terminal encoder. On Linux two existing
    // app bindings also have meaning in Neovim; do not infer PTY delivery.
    for key in ["ctrl-w", "ctrl-p", "ctrl-r", "ctrl-c", "ctrl-d"] {
        assert_eq!(shortcut(&parse(key)), None, "{key}");
    }
    for (key, action) in [("ctrl-n", Shortcut::Terminal), ("ctrl-/", Shortcut::Panels)] {
        let expected = (!cfg!(target_os = "macos")).then_some(action);
        assert_eq!(shortcut(&parse(key)), expected, "{key}");
    }
    use crate::command_palette::PaletteAction;
    for (key, action) in [
        ("o", PaletteAction::OpenDirectory),
        ("g", PaletteAction::OpenChanges),
        ("t", PaletteAction::NewWorktree),
    ] {
        assert_eq!(
            shortcut(&parse(&format!("{prefix}-shift-{key}"))),
            Some(Shortcut::Command(action))
        );
        assert_eq!(shortcut(&parse(&format!("{prefix}-{key}"))), None);
    }
    for suffix in ["7", "t", "alt-n"] {
        assert_eq!(shortcut(&parse(&format!("{prefix}-{suffix}"))), None);
    }
    assert_eq!(shortcut(&parse("escape")), None);
}

#[gpui_kit::test]
fn cancelling_a_picker_on_its_first_frame_preserves_terminal_focus(cx: &mut TestAppContext) {
    use crate::command_palette::PaletteAction;

    let fixture = open(cx);
    let terminal = fixture.view.read_with(cx, |app, cx| {
        app.terminal().unwrap().read(cx).focus_handle(cx)
    });
    for action in [PaletteAction::FindFiles, PaletteAction::SwitchSession].repeat(2) {
        cx.update_window(fixture.handle, |_, window, cx| {
            assert!(terminal.is_focused(window));
            fixture.view.update(cx, |app, cx| {
                assert!(action.run_shortcut(app, window, cx));
            });
            // Mount and cancel within a single update. Returning from this
            // callback would allow the deferred focus transfer to run.
            window.render_frame(cx);
            assert!(window.find("command").visible());
            window.press("escape", cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(terminal.is_focused(window), "{action:?} reclaimed focus");
            assert!(fixture.view.read(cx).dialogs.command_palette.is_none());
        })
        .unwrap();
    }
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn command_palette_fits_ten_results_above_the_footer(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    add_terminal(&fixture, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("titlebar-commands", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let last = window.find("command-result-9").bounds();
        assert!(last.bottom() <= window.find("commands-footer").bounds().top());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn command_palette_opens_all_changes_and_blocks_shortcuts_while_searching(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let prefix = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        let focus = fixture.view.read(cx).frame.workspace_focus.clone();
        focus.focus(window, cx);
        window.render_frame(cx);
        window.press(&format!("{prefix}-shift-p"), cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press(&format!("{prefix}-shift-t"), cx);
        assert!(fixture.view.read(cx).dialogs.worktree.is_none());
        assert!(window.has_active_dialog(cx));
        window.input("open all changes", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.dialogs.command_palette.is_none());
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), None))
        );
    });
}

/// End the fixture's foreground cat with EOF, allowing the shell to exit
/// naturally. Run the same cleanup tick as the live workspace, twice.
async fn exit_shell(fixture: &Fixture, id: &str, cx: &mut TestAppContext) {
    let session = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[id].shell.session.clone()
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, _| {
        session.status().foreground.running
    })
    .await;
    session.send_text("\x04").unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, _| {
        matches!(session.status().shell, ShellState::Exited { .. })
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.close_exited_terminals(window, cx);
            app.close_exited_terminals(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture
            .view
            .read(cx)
            .terminals_state
            .terminals
            .contains_key(id)
    })
    .await;
    assert!(fixture.backend.status(id).is_err());
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.interaction.closing_sessions.contains(id));
        assert!(app.navigation.session(id).is_none());
    });
}

#[gpui_kit::test]
async fn exiting_a_retained_shell_keeps_typing_in_the_editor(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let file = fixture.directory.path().join("typing.txt");
    std::fs::write(&file, "").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_document(repo, checkout, "typing.txt".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    let editor = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let state = fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            assert!(state.read(cx).focus_handle(cx).is_focused(window));
            window.input("before", cx);
            state
        })
        .unwrap();
    exit_shell(&fixture, &fixture.sessions[1], cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        assert_eq!(
            app.navigation.active_session.as_ref(),
            Some(&fixture.sessions[0])
        );
        assert!(editor.read(cx).focus_handle(cx).is_focused(window));
        window.input(" after", cx);
        assert_eq!(editor.read(cx).text().to_string(), "before after");
    })
    .unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "");
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn background_exit_keeps_the_picker_focused(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("titlebar-commands", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let focus = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.focused(cx).unwrap()
        })
        .unwrap();
    exit_shell(&fixture, &fixture.sessions[0], cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(focus.is_focused(window));
        window.input("toggle panels", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let before = fixture
        .view
        .read_with(cx, |app, _| app.all_panels_visible());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_ne!(
        fixture
            .view
            .read_with(cx, |app, _| app.all_panels_visible()),
        before
    );
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn visible_shell_exit_routes_input_to_the_remaining_pty(cx: &mut TestAppContext) {
    let fixture = open(cx);
    exit_shell(&fixture, &fixture.sessions[1], cx).await;
    let sibling = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let app = fixture.view.read(cx);
            let terminal = &app.terminals_state.terminals[&fixture.sessions[0]];
            assert!(terminal.view.read(cx).focus_handle(cx).is_focused(window));
            let sibling = terminal.shell.session.clone();
            window.press("z", cx);
            sibling
        })
        .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, _| {
        sibling
            .snapshot()
            .rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| cell.c == 'z'))
    })
    .await;
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn closing_a_busy_terminal_requires_consent_and_keeps_its_sibling(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let id = fixture.sessions[0].clone();
    // Busy is the last poll's answer about the foreground process group, so it
    // is waited for rather than assumed: a close that lands before the poll has
    // seen `cat` is a close of an idle terminal, which asks nothing and takes
    // the very prompt this test is about.
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .terminals_state
            .terminals
            .get(&id)
            .is_some_and(|terminal| terminal.shell.session.status().foreground.running)
    })
    .await;
    let previous_focus = cx
        .update_window(fixture.handle, |_, window, cx| {
            let focus = window.focused(cx).expect("the terminal has focus");
            // The close is behind the row's hover, so the pointer arrives on the row first.
            window.hover(SharedString::from(format!("select-session-{id}")), cx);
            window.click(SharedString::from(format!("close-session-{id}")), cx);
            focus
        })
        .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press("escape", cx);
        assert!(
            previous_focus.is_focused(window),
            "Escape restores terminal focus"
        );
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    cx.run_until_parked();
    assert!(fixture.backend.status(&id).is_ok());
    assert!(!fixture
        .view
        .read_with(cx, |app, _| app.terminals_state.terminals[&id]
            .shell
            .session
            .is_closing()));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(SharedString::from(format!("select-session-{id}")), cx);
        window.click(SharedString::from(format!("close-session-{id}")), cx);
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(
        fixture.backend.status(&id).is_ok(),
        "Enter without a selected action cancels"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.hover(SharedString::from(format!("select-session-{id}")), cx);
        window.click(SharedString::from(format!("close-session-{id}")), cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Close terminal", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture
            .view
            .read(cx)
            .terminals_state
            .terminals
            .contains_key(&id)
    })
    .await;
    assert!(fixture.backend.status(&id).is_err());
    assert!(fixture.backend.status(&fixture.sessions[1]).is_ok());
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.navigation.active_session.clone()),
        Some(fixture.sessions[1].clone())
    );
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn native_directory_picker_adds_a_checkout_without_spawning_a_shell(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let directory = tempfile::tempdir().unwrap();
    let canonical = directory.path().canonicalize().unwrap();
    let checkout = muster_core::workspace::checkout_id_for_path(canonical.to_str().unwrap());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("add-workspace", cx)
    })
    .unwrap();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(!options.files && options.directories && !options.multiple);
        Some(vec![canonical.clone()])
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .checkout(&checkout)
            .is_some()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(checkout.as_str())
        );
        assert_eq!(app.navigation.active_session, None);
        assert_eq!(app.terminals_state.terminals.len(), 2);
        let repo = app
            .navigation
            .repos
            .iter()
            .find(|repo| repo.checkouts.iter().any(|item| item.id == checkout))
            .unwrap();
        assert_eq!(repo.kind, RepoKind::Plain);
        assert!(app
            .navigation
            .checkout(&checkout)
            .unwrap()
            .sessions
            .is_empty());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(format!("select-checkout-{checkout}")).visible());
        assert!(window.try_find("worktree-crumb").is_none());
        window.click("add-workspace", cx)
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| None);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).interaction.opening
    })
    .await;
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.navigation.repos.len()),
        2
    );
    dispose(&fixture, cx);
}

/// A machine whose picker cannot open still gets a directory.
///
/// The native picker is the first answer; the path is the second. Without it,
/// adding a directory would be a button that does nothing at all on a machine
/// with no desktop portal.
#[gpui_kit::test]
async fn a_typed_path_opens_a_checkout_when_the_picker_cannot(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let directory = tempfile::tempdir().unwrap();
    let canonical = directory.path().canonicalize().unwrap();
    let checkout = muster_core::workspace::checkout_id_for_path(canonical.to_str().unwrap());
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.open_directory_fallback(window, cx));
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("open-directory-submit").is_some());
        window.input(canonical.to_str().unwrap(), cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("open-directory-submit", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .checkout(&checkout)
            .is_some()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(checkout.as_str())
        );
        assert!(
            app.dialogs.open_directory.is_none(),
            "the dialog closes once the directory is open"
        );
    });
    dispose(&fixture, cx);
}

/// A path that is not a directory says so, and the dialog stays open.
///
/// The dialog is the second answer, so it has to be able to say no: a path
/// that cannot be opened leaves the person where they were, with the reason.
#[gpui_kit::test]
async fn a_path_that_is_not_a_directory_is_refused(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.open_directory_fallback(window, cx));
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("/definitely/not/a/directory", cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("open-directory-submit", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .dialogs
            .open_directory
            .as_ref()
            .is_some_and(|draft| draft.error.is_some())
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.dialogs.open_directory.is_some(),
            "the dialog stays open with the reason on it"
        );
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
async fn a_plain_folder_with_a_running_terminal_still_leaves_the_panel(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, _| {
        app.navigation.home = Some(app.navigation.repos[0].checkouts[0].id.clone());
    });
    let directory = tempfile::tempdir().unwrap();
    let canonical = directory.path().canonicalize().unwrap();
    let checkout = muster_core::workspace::checkout_id_for_path(canonical.to_str().unwrap());
    let repo_id = muster_core::workspace::repo_id_for_path(canonical.to_str().unwrap());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("add-workspace", cx)
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![canonical.clone()]));
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .checkout(&checkout)
            .is_some()
    })
    .await;
    // Include a second checkout with the same path to catch over-broad cleanup.
    let key = (checkout.clone(), String::new());
    let retained = (fixture.checkout.clone(), String::new());
    fixture.view.update(cx, |app, _| {
        let files = &mut app.files_panel;
        for owner in [&key, &retained] {
            files.file_entries.insert(owner.clone(), Vec::new());
            files.file_request.insert(owner.clone(), 123);
            files.file_loading.insert(owner.clone());
            files.file_errors.insert(owner.clone(), "failed".into());
            files.expanded_files.insert(owner.clone());
            files
                .selected_file
                .insert(owner.0.clone(), "example.rs".into());
            files
                .external_notices
                .insert(owner.clone(), "unavailable".into());
            app.diff_pane.expanded_diffs.insert(owner.clone());
        }
        assert!(app.navigation.add_session(
            Session {
                id: "plain-folder-terminal".into(),
                checkout_id: checkout.clone(),
                name: "sh".into(),
                created_at: "now".into(),
                session_type: SessionType::Shell,
                status: SavedSessionStatus::Active,
            },
            None,
        ));
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover(SharedString::from(format!("fold-repo-{repo_id}")), cx);
        window.click(SharedString::from(format!("actions-{repo_id}")), cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // A plain folder's menu is the separator-less single item at index 0.
        window.within("items").click(0usize, cx);
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Remove from panel", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .navigation
            .checkout(&checkout)
            .is_none()
    })
    .await;
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture
            .view
            .read(cx)
            .terminals_state
            .terminals
            .contains_key("plain-folder-terminal")
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.active_checkout.is_none());
        assert!(app.navigation.active_session.is_none());
        let files = &app.files_panel;
        for (entry, present) in [(&key, false), (&retained, true)] {
            assert_eq!(files.file_entries.contains_key(entry), present);
            assert_eq!(files.file_request.contains_key(entry), present);
            assert_eq!(files.file_loading.contains(entry), present);
            assert_eq!(files.file_errors.contains_key(entry), present);
            assert_eq!(files.expanded_files.contains(entry), present);
            assert_eq!(files.selected_file.contains_key(&entry.0), present);
            assert_eq!(files.external_notices.contains_key(entry), present);
            assert_eq!(app.diff_pane.expanded_diffs.contains(entry), present);
        }
        assert_eq!(app.navigation.repos.len(), 1);
        assert!(app.interaction.toasts.latest_error().is_none());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(format!("select-checkout-{checkout}"))
            .is_none());
        assert!(window.try_find(format!("actions-{repo_id}")).is_none());
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// The words a Pi row says, and whether it moves.
///
/// A blocked turn has its own static badge, not a fabricated task note.
#[test]
fn a_pi_row_says_what_pi_is_doing() {
    use crate::sidebar::pi_row_state;
    use crate::terminal::PiTaskState;

    let working = pi_row_state(Some(PiTaskState::Working));
    assert_eq!(working.note, "working");
    assert!(
        working.working,
        "a turn that is running is the one that moves"
    );
    assert!(!working.failed);

    let failed = pi_row_state(Some(PiTaskState::Error));
    assert_eq!(failed.note, "last task failed");
    assert!(!failed.working);
    assert!(failed.failed);

    let done = pi_row_state(Some(PiTaskState::Done));
    assert_eq!(done.note, "task complete");
    assert!(!done.working);
    assert!(!done.failed);

    let blocked = pi_row_state(Some(PiTaskState::Blocked));
    assert_eq!(blocked.note, "");
    assert!(!blocked.working);
    assert!(!blocked.failed);

    let idle = pi_row_state(None);
    assert_eq!(idle.note, "");
    assert!(!idle.working);
    assert!(!idle.failed);
}

#[gpui_kit::test]
fn pi_badges_require_a_live_pi_foreground(cx: &mut TestAppContext) {
    use crate::sidebar::pi_badge;
    use crate::terminal::{PiTaskState, ShellState};
    let fixture = open(cx);
    let mut status = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[&fixture.sessions[0]]
            .shell
            .session
            .status()
    });
    status.shell = ShellState::Running;
    status.foreground.app = Some("pi".into());
    for (task, expected) in [
        (PiTaskState::Idle, None),
        (PiTaskState::Working, Some("Working")),
        (PiTaskState::Done, Some("Done")),
        (PiTaskState::Error, Some("Failed")),
        (PiTaskState::Blocked, Some("Blocked")),
    ] {
        status.pi_task = Some(task);
        assert_eq!(pi_badge(&status), expected);
    }
    status.foreground.app = Some("nvim".into());
    assert_eq!(pi_badge(&status), None);
    status.foreground.app = Some("pi".into());
    status.poll_error = Some("unavailable".into());
    assert_eq!(pi_badge(&status), None);
    dispose(&fixture, cx);
}

fn pick_session(fixture: &Fixture, index: usize, stale: bool, cx: &mut TestAppContext) {
    for step in 0..4 {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            match step {
                0 => window.click("titlebar-commands", cx),
                1 => window.input("switch session", cx),
                2 => window.press("enter", cx),
                _ => {
                    assert!(window.has_active_dialog(cx));
                    if index == 1 {
                        window.press("down", cx);
                    }
                    if stale {
                        fixture.view.update(cx, |app, _| {
                            app.navigation.archived.insert(fixture.checkout.clone());
                        });
                    }
                    window.press("enter", cx);
                }
            }
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn session_picker_preserves_edits_until_explicit_discard(cx: &mut TestAppContext) {
    switch_from_draft(cx, "Discard").await;
}

#[gpui_kit::test]
async fn session_picker_preserves_edits_until_explicit_save(cx: &mut TestAppContext) {
    switch_from_draft(cx, "Save").await;
}

async fn switch_from_draft(cx: &mut TestAppContext, choice: &str) {
    let fixture = open(cx);
    let path = fixture.directory.path().join("draft.rs");
    std::fs::write(&path, "// original\n").unwrap();
    let initial = fixture
        .view
        .read_with(cx, |app, _| app.navigation.active_session.clone().unwrap());
    let index = fixture
        .sessions
        .iter()
        .position(|id| *id != initial)
        .unwrap();
    let target = &fixture.sessions[index];
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "draft.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let editor = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .entity_id();
        window.click(("input", editor), cx);
        window.input("unsaved", cx);
    })
    .unwrap();
    // A destination which closes before the decision completes cannot
    // take the draft with it.
    fixture.view.update(cx, |app, _| {
        app.document_pane.document_view.as_mut().unwrap().saving = true;
    });
    pick_session(&fixture, index, false, cx);
    assert!(!confirmation_open(fixture.handle, cx));
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.interaction.closing_sessions.insert(target.clone());
            app.document_pane.document_view.as_mut().unwrap().saving = false;
            app.continue_document_transition(window, cx);
            assert_eq!(app.navigation.active_session.as_ref(), Some(&initial));
            let editor = app.document_pane.document_view.as_ref().unwrap();
            assert!(
                editor.is_dirty() && editor.state.read(cx).text().to_string().contains("unsaved")
            );
            app.interaction.closing_sessions.remove(target);
        });
    })
    .unwrap();
    pick_session(&fixture, index, false, cx);
    assert!(!confirmation_open(fixture.handle, cx));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "// original\n");
    for answer in ["Cancel", choice] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let app = fixture.view.read(cx);
            assert_eq!(app.navigation.active_session.as_ref(), Some(target));
            assert!(app.document_pane.document_view.is_none());
            assert!(app.document_pane.pending_document_transition.is_none());
            assert!(app
                .document_pane
                .drafts
                .contains_key(&(fixture.checkout.clone(), "draft.rs".into())));
            window.click("close-view-draft.rs", cx);
        })
        .unwrap();
        assert!(confirmation_open(fixture.handle, cx));
        answer_confirmation(fixture.handle, answer, cx);
        cx.run_until_parked();
    }
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.drafts.is_empty()
    })
    .await;
    let disk = std::fs::read_to_string(&path).unwrap();
    if choice == "Save" {
        assert!(disk.contains("unsaved"));
    } else {
        assert_eq!(disk, "// original\n");
    }
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn session_picker_switches_live_terminals_and_rechecks_archives(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let initial = fixture
        .view
        .read_with(cx, |app, _| app.navigation.active_session.clone().unwrap());
    let index = fixture
        .sessions
        .iter()
        .position(|id| *id != initial)
        .unwrap();
    let target = fixture.sessions[index].clone();
    let entity = fixture.view.read_with(cx, |app, _| {
        app.terminals_state.terminals[&target].view.entity_id()
    });
    for stale in [true, false] {
        pick_session(&fixture, index, stale, cx);
        fixture.view.update(cx, |app, _| {
            assert_eq!(
                app.navigation.active_session.as_ref(),
                Some(if stale { &initial } else { &target })
            );
            assert_eq!(
                app.terminals_state.terminals[&target].view.entity_id(),
                entity
            );
            app.navigation.archived.remove(&fixture.checkout);
        });
    }
    dispose(&fixture, cx);
}

/// A terminal row for a Pi that is working says so, and says the program's name.
///
/// The whole path, from the operating system's own answer about what is in
/// front of the shell to the words on the row: a link called `pi` is a process
/// the OS calls Pi, and the report it writes is the one the row wears.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[gpui_kit::test]
async fn a_pi_terminal_row_says_what_pi_is_doing(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let pi = fixture.directory.path().join("pi");
    std::os::unix::fs::symlink("/bin/sh", &pi).unwrap();
    let id = format!("pi-session-{}", std::process::id());
    let checkout = fixture.checkout.clone();
    let command = format!(
        "{} -c 'while :; do state=working; if test -f blocked; then state=blocked; fi; printf \"\\033]7501;state=$state\\007\"; sleep 0.1; done'\n",
        pi.display()
    );
    fixture.view.update(cx, |app, cx| {
        // Session search also matches the repository name. A random tempdir
        // suffix containing "pi" would make the other two shells match too.
        app.navigation.repos[0].name = "workspace".into();
        let mut config = TerminalSessionConfig::new(
            id.clone(),
            fixture.directory.path().to_owned(),
            80,
            24,
            Some(PathBuf::from("/bin/sh")),
        );
        // An interactive shell, because job control is what puts a command in
        // front of the shell.
        config.args = Some(Vec::new());
        config.status_interval = Duration::from_millis(20);
        let shell = app.terminals_state.owner.spawn(config).unwrap();
        let terminal =
            cx.new(|cx| TerminalView::new(shell.session.clone(), shell.metrics.clone(), cx));
        app.terminals_state.terminals.insert(
            id.clone(),
            LiveTerminal {
                checkout_id: checkout.clone(),
                view: terminal,
                shell: shell.clone(),
            },
        );
        app.navigation.add_session(
            Session {
                id: id.clone(),
                checkout_id: checkout,
                name: "sh".into(),
                created_at: "test".into(),
                session_type: SessionType::Shell,
                status: SavedSessionStatus::Active,
            },
            None,
        );
        shell.session.send_text(&command).unwrap();
    });

    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, cx| {
        window.render_frame(cx);
        window
            .try_find(format!("select-session-{id}"))
            .and_then(|row| row.label().map(str::to_owned))
            .is_some_and(|label| label.contains("working"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let label = window
            .find(format!("select-session-{id}"))
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(
            label.contains("Pi"),
            "the row names the program that is in front: {label}"
        );
        assert!(
            label.contains("working"),
            "the row says what the program is doing: {label}"
        );
        window.click(format!("fold-checkout-{}", fixture.checkout), cx);
        window.render_frame(cx);
        assert!(window
            .try_find(format!("folded-pi-{}", fixture.checkout))
            .is_none());
    })
    .unwrap();
    // Keep the picker open while the inactive PTY changes its status.
    use gpui_kit::component::IndexPath;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.start_maintenance(cx);
            assert!(
                crate::command_palette::PaletteAction::SwitchSession.run_shortcut(app, window, cx)
            );
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.input("pi", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let focus = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let row = window.find(IndexPath::new(0));
            assert!(row.label().unwrap().ends_with(" · Working"));
            assert_eq!(row.selected(), Some(true));
            window.focused(cx).unwrap()
        })
        .unwrap();
    std::fs::write(fixture.directory.path().join("blocked"), "").unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, cx| {
        window.render_frame(cx);
        window
            .try_find(format!("folded-pi-{}", fixture.checkout))
            .is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let row = window.find(IndexPath::new(0));
        assert!(
            row.label().unwrap().ends_with(" · Blocked"),
            "{:?}",
            row.label()
        );
        assert_eq!(row.selected(), Some(true));
        assert!(focus.is_focused(window));
        assert!(window.try_find(IndexPath::new(1)).is_none());
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let label = window.find(format!("select-checkout-{}", fixture.checkout));
        assert!(label.label().unwrap_or_default().contains("Pi: 1 blocked"));
        window.click(format!("fold-checkout-{}", fixture.checkout), cx);
        window.render_frame(cx);
        assert!(window
            .try_find(format!("folded-pi-{}", fixture.checkout))
            .is_none());
        assert!(window
            .find(format!("select-session-{id}"))
            .label()
            .unwrap_or_default()
            .contains("blocked"));
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn workdir_spacing_is_the_same_after_expanded_and_folded_repositories(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let directory = tempfile::tempdir().unwrap();
    let opened = navigation::open_directory(directory.path()).unwrap();
    let next = format!("heading-{}", opened.repo.id);
    fixture.view.update(cx, |app, cx| {
        app.navigation.merge(opened, false);
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let last = window
            .find(format!("new-terminal-{}", fixture.checkout))
            .bounds();
        assert_eq!(
            window.find(next.clone()).bounds().top() - last.bottom(),
            px(8.)
        );
        window.click(format!("fold-repo-{}", fixture.repo_id), cx);
        window.render_frame(cx);
        let folded = window.find(format!("heading-{}", fixture.repo_id)).bounds();
        assert_eq!(window.find(next).bounds().top() - folded.bottom(), px(8.));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn open_sidebar_filters_empty_worktrees_without_losing_folds(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let id = fixture.checkout.clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.folded_checkouts.insert(id.clone());
            app.switch_sidebar_view(true);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("show-workspaces").is_some());
        fixture.view.update(cx, |app, cx| {
            for (kind, path) in [(ViewKind::Diff, None), (ViewKind::Preview, Some("code.rs"))] {
                app.navigation.pin_view(ViewPin {
                    checkout_id: id.clone(),
                    kind,
                    path: path.map(String::from),
                });
            }
            cx.notify();
        });
        for compact in [false, true] {
            fixture.view.update(cx, |app, cx| {
                app.frame.appearance.compact_open_items = compact;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("show-workspaces").is_none());
            assert!(window.try_find("select-view-changes").is_some());
            assert!(window.try_find("select-view-code.rs").is_some());
            assert!(window.try_find(format!("new-terminal-{id}")).is_some());
            assert_eq!(
                window
                    .try_find(format!("heading-{}", fixture.repo_id))
                    .is_some(),
                !compact
            );
        }
        fixture.view.update(cx, |app, cx| {
            app.navigation.folded_checkouts.insert(id.clone());
            assert_eq!(app.open_count(app.navigation.checkout(&id).unwrap()), 2);
            app.switch_sidebar_view(false);
            assert!(app.navigation.folded_checkouts.remove(&id));
            app.switch_sidebar_view(true);
            assert!(app.navigation.folded_checkouts.contains(&id));
            cx.notify();
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn only_the_workspaces_header_opens_directories_in_the_sidebar(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // A long tree must still fit its panel without a pinned footer.
    let directory = tempfile::tempdir().unwrap();
    for index in 0..12 {
        let root = directory.path().join(format!("root-{index}"));
        std::fs::create_dir_all(&root).unwrap();
        let opened = navigation::open_directory(&root).unwrap();
        fixture
            .view
            .update(cx, |app, _| app.navigation.merge(opened, true));
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let panel = window.find("navigation-panel");
        assert!(
            panel.bounds().bottom() <= viewport.height,
            "the sidebar panel hangs below the window: {:?} in {:?}",
            panel.bounds(),
            viewport
        );
        let heading = window.find("workspaces-heading").bounds();
        let open = window.find("add-workspace");
        assert_eq!(open.label(), Some("Open directory"));
        assert!(open.bounds().right() <= panel.bounds().right());
        assert_eq!(heading.size.height, px(33.)); // 32 px row plus its bottom border.
        assert!(heading.contains(&open.bounds().center()));
        assert!(open.visible());
        assert!(window.try_find("open-directory").is_none());
        assert!(window.try_find("open-directory-hint").is_none());

        let scroll = fixture.view.read(cx).frame.scroll.clone();
        assert_eq!(heading.bottom(), scroll.bounds().top());
        assert!(scroll.max_offset().y > px(0.));
        let repo = &fixture.repo_id;
        let row = window.find(format!("heading-{repo}")).bounds();
        let icon = window.find(format!("repo-glyph-{repo}")).bounds();
        let menu = window.find(format!("actions-{repo}")).bounds();
        let name = window.find(format!("repo-name-{repo}")).bounds();
        assert_eq!(row.size.height, px(30.));
        assert_eq!(icon.center().y, row.center().y);
        assert_eq!(menu.center().y, row.center().y);
        assert!((name.center().y - row.center().y).as_f32().abs() <= 1.);
        let add = open.bounds();
        scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y));
        window.render_frame(cx);
        assert!(scroll.offset().y < px(0.));
        assert_eq!(window.find("workspaces-heading").bounds(), heading);
        assert_eq!(window.find("add-workspace").bounds(), add);
        assert!(window.find("add-workspace").visible());
    })
    .unwrap();
    close(&fixture, cx);
}
