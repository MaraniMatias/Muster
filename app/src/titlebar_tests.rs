//! Integration tests draw the production title bar over the fixtures the
//! sidebar tests already open: the crumbs, the menus they open, and the window
//! the bar belongs to.
//!
//! The window here is the test platform's, which answers `start_window_move`
//! with `unimplemented!()`. That is what gives the drag case its teeth: a press
//! that reached the bar would ask the platform to move the window and take the
//! test down with it, so surviving the gesture is the assertion.

use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{px, TestAppContext};

use super::sidebar_tests::{close, dispose, open, open_git, pointer_move, GitFixture};
use super::*;
use crate::tooltip::SHOW_DELAY;

/// Profile selection is intentionally immutable for the lifetime of a
/// process. Run the Dev fixture in a child to leave other tests untouched.
#[gpui_kit::test]
fn dev_profile_marks_the_window_without_covering_its_controls(cx: &mut TestAppContext) {
    const CHILD: &str = "MUSTER_TEST_DEV_TITLE";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "dev_profile_marks_the_window_without_covering_its_controls",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!home.path().join(".muster").exists());
        return;
    }
    launch_profile(["Muster".into(), "--dev".into()])
        .activate()
        .unwrap();
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(gpui_kit::size(px(900.), px(600.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        let badge = window.find("dev-profile");
        assert!(badge.visible());
        assert!(badge.bounds().right() <= window.find("repo-crumb").bounds().left());
        assert!(
            window.find("worktree-crumb").bounds().right()
                <= window.find("titlebar-commands").bounds().left()
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The bar is the window's own chrome, the crumbs name where the window is, and
/// the actions sit at the far end of it.
#[gpui_kit::test]
fn the_bar_draws_the_crumb_line_over_the_actions(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(window.find("title-bar").visible(), "the bar is the chrome");
        assert!(window.try_find("dev-profile").is_none());
        assert!(window.find("repo-crumb").visible());
        assert!(window.find("item-crumb").visible());
        assert!(
            window.try_find("worktree-crumb").is_none(),
            "a plain directory has no worktree level to name"
        );
        let crumb = window.find("repo-crumb").bounds();
        let settings = window.find("settings").bounds();
        let action = window.find("toggle-panels").bounds();
        let commands = window.find("titlebar-commands").bounds();
        assert!(crumb.right() <= commands.left() && commands.right() <= settings.left());
        assert_eq!(crumb.size.height, settings.size.height);
        assert_eq!(settings.size.height, action.size.height);
        assert!(window.find("settings").visible());
        assert!(
            crumb.bottom() <= px(32.),
            "the crumb line belongs to the 32px bar"
        );
        assert!(
            action.right() < crumb.left() && crumb.right() < settings.left(),
            "the crumbs, Settings and panel action keep separate space: {crumb:?}, {settings:?}, {action:?}"
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn a_long_document_path_preserves_the_drag_strip_and_panel_toggle(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = format!("src/{}file.rs", "deep-directory/".repeat(20));
    fixture.view.update(cx, |app, cx| {
        app.document_pane.open_document = Some((
            fixture.checkout.clone(),
            crate::document::DocumentPreview::Text(muster_core::files::FilePreview {
                path: path.clone(),
                text: String::new(),
            }),
        ));
        cx.notify();
    });
    for width in [900., 1139., 1140., 1440.] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.resize(gpui_kit::size(px(width), px(720.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            for (expanded, label) in [(true, "Hide panels"), (false, "Show panels")] {
                let toggle = window.find("toggle-panels");
                let item = window.find("item-crumb");
                let drag = window.find("titlebar-drag-space").bounds();
                let commands = window.find("titlebar-commands").bounds();
                assert_eq!(toggle.expanded(), Some(expanded));
                assert_eq!(toggle.label(), Some(label));
                let hint = window.try_find("titlebar-panels-hint");
                assert_eq!(
                    hint.is_some(),
                    cfg!(target_os = "macos") && !expanded && width >= 1140.
                );
                if let Some(hint) = hint {
                    assert!(hint.visible() && hint.bounds().right() <= toggle.bounds().right());
                }
                assert_eq!(toggle.bounds().size.height, px(24.));
                assert_eq!(item.label(), Some(path.as_str()));
                assert!(toggle.bounds().right() <= window.find("repo-crumb").bounds().left());
                assert!(item.bounds().right() <= drag.left());
                assert!(drag.size.width >= px(48.) && drag.right() <= commands.left());
                assert!(commands.right() <= window.find("settings").bounds().left());
                assert!(window.find("settings").bounds().right() <= window.viewport_size().width);
                window.click("toggle-panels", cx);
                window.render_frame(cx);
            }
        })
        .unwrap();
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
fn command_hint_yields_to_the_drag_strip_on_compact_windows(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let long = format!("feature/{}", "a-long-branch-name-".repeat(12));
    add_branch(&fixture, &long, true, cx);
    for (width, show_hint) in [(1440., true), (900., false)] {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.resize(size(px(width), px(600.)));
            window.bounds_changed(cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let commands = window.find("titlebar-commands");
            assert_eq!(commands.label(), Some("Open command palette"));
            let button = commands.bounds();
            assert!(window.find("worktree-crumb").bounds().right() + px(8.) <= button.left());
            assert!(button.right() <= window.find("settings").bounds().left());
            assert!(window.find("toggle-panels").bounds().right() <= px(width));
            let hint = window.try_find("titlebar-commands-hint");
            assert_eq!(hint.is_some(), show_hint);
            if let Some(hint) = hint {
                assert!(hint.visible());
                assert!(hint.bounds().right() <= button.right());
            }
        })
        .unwrap();
    }
    close(&fixture, cx);
}

/// Each crumb says what the sidebar says about the same thing: the repository,
/// the branch a Git one is on, and the terminal open inside it.
#[gpui_kit::test]
fn the_crumbs_say_what_the_sidebar_says(cx: &mut TestAppContext) {
    let plain = open(cx);
    let repo_name = plain
        .view
        .read_with(cx, |app, _| app.navigation.repos[0].name.clone());
    cx.update_window(plain.handle, |_, window, _| {
        assert_eq!(window.find("repo-crumb").label(), Some(repo_name.as_str()));
        assert!(
            matches!(window.find("item-crumb").label(), Some("sh" | "cat")),
            "the crumb names the terminal that is presented: {:?}",
            window.find("item-crumb").label()
        );
    })
    .unwrap();
    dispose(&plain, cx);

    let git = open_git(cx);
    cx.update_window(git.handle, |_, window, _| {
        assert_eq!(window.find("repo-crumb").label(), Some("repo"));
        assert_eq!(window.find("worktree-crumb").label(), Some("main"));
        assert!(
            window.try_find("item-crumb").is_none(),
            "a workdir with no terminal open has none to name"
        );
    })
    .unwrap();
    close(&git, cx);
}

/// Each level keeps its identity even when a long name is truncated.
#[test]
fn a_crumb_wears_the_glyph_of_the_row_it_names() {
    assert_eq!(
        crumb_glyph(Crumb::Workdir, None),
        CrumbGlyph::Named(IconName::Folder)
    );
    assert_eq!(
        crumb_glyph(Crumb::Worktree, None),
        CrumbGlyph::Named(IconName::GitBranch)
    );
    assert_eq!(
        crumb_glyph(Crumb::Item, None),
        CrumbGlyph::Named(IconName::SquareTerminal)
    );
    // The base a change set is measured from is not a level of the sidebar, so it
    // wears the comparison's own glyph rather than the branch's.
    assert_eq!(
        crumb_glyph(Crumb::Origin, None),
        CrumbGlyph::Named(IconName::GitCompare)
    );
}

/// A crumb that names a file wears that file's own icon, under the last segment of its path:
/// an icon resolves from a name alone, and a path with separators in it finds no rule.
#[test]
fn a_crumb_naming_a_file_wears_that_files_icon() {
    assert_eq!(
        crumb_glyph(Crumb::Item, Some("main.rs")),
        CrumbGlyph::File("main.rs".into())
    );
}

/// One open name for the whole line: opening one crumb closes the others rather
/// than stacking them.
#[gpui_kit::test]
fn opening_one_crumb_closes_the_previous_one(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("repo-crumb", cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Workdir)
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            window.find("workdir-open-directory").visible(),
            "the workdir menu opened"
        );
        // A searchable palette, not a plain list of rows.
        assert!(
            window.find("command").visible(),
            "the menu has a search field"
        );
        assert!(
            // The panel is 288px wide and its own border and 4px inset take
            // 10 of them, which is what Zed's rounded panel costs.
            window.find("command").bounds().size.width >= px(276.)
                && window.find("command").bounds().size.width <= px(288.)
        );
        window.click("worktree-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Worktree)
    );
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(
            window.try_find("workdir-open-directory").is_none(),
            "the workdir menu closed with its crumb"
        );
        assert!(
            window.find("worktree-new").visible(),
            "the worktree menu opened in its place"
        );
        let row = window.find("crumb-menu-row-0").bounds();
        let separator = window.find("crumb-menu-separator").bounds();
        assert!(
            (row.left().as_f32() - separator.left().as_f32()).abs() <= 1.
                && (row.right().as_f32() - separator.right().as_f32()).abs() <= 1.,
            "menu row should span the same content width as the footer: {row:?} vs {separator:?}"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The session crumb is controlled by the same open name as the searchable crumbs.
#[gpui_kit::test]
fn opening_the_session_menu_closes_the_previous_crumb(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("item-crumb", cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Item)
    );

    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.find("item-new-terminal").visible());
        window.click("repo-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Workdir)
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.try_find("item-new-terminal").is_none());
        window.click("item-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Item)
    );
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(window.find("item-new-terminal").visible());
        assert!(window.try_find("workdir-open-directory").is_none());
        assert!(
            // The panel is 288px wide and its own border and 4px inset take
            // 10 of them, which is what Zed's rounded panel costs.
            window.find("command").bounds().size.width >= px(276.)
                && window.find("command").bounds().size.width <= px(288.)
        );
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn explicit_terminal_selection_closes_file_document_and_keeps_terminal(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, cx| {
        let other = format!("other-checkout:{}", fixture.checkout);
        app.document_pane.open_document = Some((
            other,
            crate::document::DocumentPreview::Text(muster_core::files::FilePreview {
                path: "source.rs".into(),
                text: "fn main() {}".into(),
            }),
        ));
        cx.notify();
    });
    let session = fixture.sessions[0].clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("close-document").is_none());
        window.click(format!("select-session-{session}"), cx);
    })
    .unwrap();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.document_pane.open_document.is_none()));
    assert!(fixture.view.read_with(cx, |app, _| app
        .terminals_state
        .terminals
        .contains_key(&session)));
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn a_document_crumb_can_return_to_the_retained_session(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |app, cx| {
        app.document_pane.open_document = Some((
            fixture.checkout.clone(),
            crate::document::DocumentPreview::Text(muster_core::files::FilePreview {
                path: "source.rs".into(),
                text: "fn main() {}".into(),
            }),
        ));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("item-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("item-new-terminal").is_none());
        window.click("crumb-menu-row-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.open_document.is_none());
        assert_eq!(
            app.navigation.active_session.as_ref(),
            fixture.sessions.first()
        );
    });
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn closing_a_document_restores_the_retained_terminal(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let session = fixture.sessions[0].clone();
    fixture.view.update(cx, |app, cx| {
        app.document_pane.open_document = Some((
            fixture.checkout.clone(),
            crate::document::DocumentPreview::Text(muster_core::files::FilePreview {
                path: "source.rs".into(),
                text: "fn main() {}".into(),
            }),
        ));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("close-document", cx);
        window.render_frame(cx);
        assert!(window.try_find("close-document").is_none());
        assert!(fixture.view.read_with(cx, |app, _| app
            .terminals_state
            .terminals
            .contains_key(&session)));
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn checkout_change_hides_another_checkouts_document(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let other_dir = tempfile::tempdir().unwrap();
    let opened = navigation::open_directory(other_dir.path()).unwrap();
    let other_checkout = opened.checkout_id.clone();
    fixture.view.update(cx, |app, cx| {
        app.navigation.merge(opened, false);
        app.document_pane.open_document = Some((
            other_checkout,
            crate::document::DocumentPreview::Text(muster_core::files::FilePreview {
                path: "elsewhere.rs".into(),
                text: "wrong checkout".into(),
            }),
        ));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("close-document").is_none());
        assert!(window.find("repo-crumb").visible());
    })
    .unwrap();
    close(&fixture, cx);
}

/// Filtering changes which rows are visible, not the target of the original row.
#[gpui_kit::test]
fn a_filtered_worktree_selection_targets_the_matching_checkout(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let target = add_branch(&fixture, "feature/filtered-target", false, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-crumb", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("filtered-target", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.navigation.active_checkout.clone()),
        Some(target)
    );
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        None,
        "confirming a row closes its menu"
    );
    close(&fixture, cx);
}

/// Archived and missing checkouts stay in the picker as disabled rows.
#[gpui_kit::test]
fn archived_and_missing_worktrees_cannot_be_selected(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let target = add_branch(&fixture, "feature/unavailable-target", false, cx);
    fixture.view.update(cx, |app, cx| {
        app.navigation.archived.insert(target.clone());
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-crumb", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("unavailable-target", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.navigation.active_checkout.clone()),
        Some(fixture.checkout.clone())
    );

    fixture.view.update(cx, |app, cx| {
        app.navigation.archived.remove(&target);
        app.navigation
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == target)
            .unwrap()
            .is_missing = true;
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.navigation.active_checkout.clone()),
        Some(fixture.checkout.clone())
    );
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Worktree),
        "an unavailable row did not dismiss the picker"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
fn detached_worktree_uses_the_titlebar_label(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| {
        app.navigation
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == fixture.checkout)
            .unwrap()
            .branch = None;
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, _| {
        assert_eq!(window.find("worktree-crumb").label(), Some("Detached"));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn a_saved_session_without_a_live_terminal_has_no_item_crumb(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, cx| {
        let revision = app.navigation.revision;
        app.navigation.add_session(
            Session {
                id: "not-presented".into(),
                checkout_id: fixture.checkout.clone(),
                name: "shell".into(),
                created_at: "test".into(),
                session_type: SessionType::Shell,
                status: SavedSessionStatus::Active,
            },
            Some(revision),
        );
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, _| {
        assert!(window.try_find("item-crumb").is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

/// Opening a plain folder from the titlebar is the same directory choice the
/// sidebar offers, without starting a terminal or creating a Git worktree.
#[gpui_kit::test]
async fn the_repo_menu_opens_a_plain_directory_without_spawning_a_terminal(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let directory = tempfile::tempdir().unwrap();
    let canonical = directory.path().canonicalize().unwrap();
    let checkout = muster_core::workspace::checkout_id_for_path(canonical.to_str().unwrap());

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("repo-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.find("workdir-open-directory").visible());
        window.click("workdir-open-directory", cx);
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
        let repo = app
            .navigation
            .repos
            .iter()
            .find(|repo| repo.checkouts.iter().any(|item| item.id == checkout))
            .unwrap();
        assert_eq!(repo.kind, RepoKind::Plain);
        assert_eq!(
            app.navigation.active_checkout.as_deref(),
            Some(checkout.as_str())
        );
        assert_eq!(app.navigation.active_session, None);
        assert!(
            app.terminals_state.terminals.is_empty(),
            "opening a directory starts no shell"
        );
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
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn starting_a_worktree_closes_the_picker_before_opening_the_dialog(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("worktree-new", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.dialogs.worktree.is_some()));
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        None
    );
    close(&fixture, cx);
}

/// Empty bar space is the window's to drag; a crumb is the crumb's, even when
/// the gesture that follows looks exactly like a drag.
#[gpui_kit::test]
fn a_press_that_starts_on_a_crumb_does_not_move_the_window(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let before = cx
        .update_window(fixture.handle, |_, window, _| window.viewport_size())
        .unwrap();
    let from = cx
        .update_window(fixture.handle, |_, window, _| {
            window.find("item-crumb").bounds().center()
        })
        .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.drag(from, gpui_kit::point(px(600.), px(600.)), cx)
    })
    .unwrap();
    cx.run_until_parked();
    // The press was the crumb's: it opened its menu rather than moving anything.
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(Crumb::Item)
    );
    assert_eq!(
        cx.update_window(fixture.handle, |_, window, _| window.viewport_size())
            .unwrap(),
        before,
        "a drag that started on a crumb left the window where it was"
    );
    dispose(&fixture, cx);
}

/// A name too long for the line gives up whole segments rather than characters,
/// keeps saying what it names, and never reaches the actions at the far end.
#[gpui_kit::test]
fn a_long_name_gives_up_segments_and_keeps_saying_what_it_names(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // A name longer than any bar this window can be given: the line has to give
    // something up for it whatever the width.
    let long = format!("feature/{}", "a-long-branch-name-".repeat(12));
    add_branch(&fixture, &long, true, cx);
    cx.update_window(fixture.handle, |_, window, _| {
        let crumb = window.find("worktree-crumb");
        assert_eq!(
            crumb.label(),
            Some(long.as_str()),
            "the whole name is what the crumb still says"
        );
        assert!(
            crumb.bounds().size.width < sidebar_text_width(window, &long, 13.),
            "a name the line cannot hold gave something up"
        );
        assert!(
            crumb.bounds().size.width > px(300.),
            "the branch gets the space the short repo crumb leaves unused"
        );
        let settings = window.find("settings").bounds();
        let action = window.find("toggle-panels").bounds();
        assert!(
            action.right() < crumb.bounds().left() && crumb.bounds().right() < settings.left(),
            "the crumbs, Settings and panel action keep separate space: {:?}, {settings:?}, {action:?}",
            crumb.bounds()
        );
    })
    .unwrap();
    close(&fixture, cx);
}

const PANELS_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-/"
} else {
    "ctrl-/"
};

#[gpui_kit::test]
async fn focus_mode_keeps_the_pty_and_restores_the_stacked_split(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let terminal = fixture
        .view
        .read_with(cx, |app, _| app.terminal().unwrap().clone());
    let session = terminal.read_with(cx, |view, _| Arc::clone(view.session()));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("inspector-layout", cx);
        window.render_frame(cx);
        let sidebar = window.find("navigation-panel").bounds();
        let inspector = window.find("inspector-panel").bounds();
        assert_eq!(sidebar.bottom(), inspector.top());
        let body = window.find("muster-terminal").bounds();
        let (columns, rows) = terminal.read(cx).applied_size();

        window.press(PANELS_KEY, cx);
        window.render_frame(cx);
        let focused = window.find("muster-terminal").bounds();
        assert_eq!(focused.top(), px(HEADER_HEIGHT));
        assert_eq!(focused.size.width, window.viewport_size().width);
        assert_eq!(focused.size.height, body.size.height);
        let grid = terminal.read(cx).applied_size();
        assert!(grid.0 > columns);
        assert_eq!(grid.1, rows);
        assert!(terminal.read(cx).focus_handle(cx).is_focused(window));
        window.press("q", cx);

        window.click("toggle-panels", cx);
        window.render_frame(cx);
        assert_eq!(window.find("navigation-panel").bounds(), sidebar);
        assert_eq!(window.find("inspector-panel").bounds(), inspector);
        assert_eq!(window.find("muster-terminal").bounds(), body);
        assert_eq!(terminal.read(cx).applied_size(), (columns, rows));
        let active = fixture.view.read(cx).terminal().unwrap();
        assert_eq!(active.entity_id(), terminal.entity_id());
        assert!(Arc::ptr_eq(active.read(cx).session(), &session));
        assert!(active.read(cx).focus_handle(cx).is_focused(window));
        window.press("z", cx);
    })
    .unwrap();
    // The fixture's unsubmitted input is echoed by the PTY, not by the view.
    let echo_row = || {
        session.snapshot().rows.iter().position(|row| {
            row.cells
                .iter()
                .map(|cell| cell.c)
                .take_while(|&c| c != ' ')
                .eq(['q', 'z'])
        })
    };
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        session.applied_size() == terminal.read(cx).applied_size() && echo_row().is_some()
    })
    .await;
    // Hit the same two cells from the restored grid's origin, not the
    // full-width canvas that was on screen when the first key was typed.
    cx.update_window(fixture.handle, |_, window, cx| {
        let bounds = window.find("muster-terminal").bounds();
        let view = terminal.read(cx);
        let (columns, rows) = view.applied_size();
        let width = bounds.size.width / f32::from(columns);
        let height = (view.drawn_bottom().unwrap() - bounds.top()) / f32::from(rows);
        let y = bounds.top() + height * (echo_row().unwrap() as f32 + 0.6);
        let cell = |column: f32| gpui_kit::point(bounds.left() + width * column, y);
        window.drag(cell(0.7), cell(1.7), cx);
        assert_eq!(session.selection_text().as_deref(), Some("qz"));
    })
    .unwrap();
    dispose(&fixture, cx);
}

#[gpui_kit::test]
fn hiding_a_focused_inspector_keeps_the_restore_shortcut_over_a_diff(cx: &mut TestAppContext) {
    let fixture = open(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.diff_pane.open_diff = Some((fixture.checkout.clone(), None));
            cx.notify();
        });
        window.render_frame(cx);
        let inspector = fixture.view.read(cx).frame.files_panel_focus.clone();
        inspector.focus(window, cx);
        window.render_frame(cx);
        assert!(inspector.is_focused(window));
        window.press(PANELS_KEY, cx);
        window.render_frame(cx);
        assert!(window.try_find("inspector-panel").is_none());
        assert!(fixture
            .view
            .read(cx)
            .frame
            .workspace_focus
            .is_focused(window));
        window.press(PANELS_KEY, cx);
        assert!(window.find("inspector-panel").visible());
        let app = fixture.view.read(cx);
        assert!(app.diff_pane.open_diff.is_some());
        assert!(!app
            .terminal()
            .unwrap()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window));
    })
    .unwrap();
    dispose(&fixture, cx);
}

/// Hiding the panels is not a reason to take the keyboard off what is being read.
///
/// The shortcut and the bar's own button are the same action, and a change set
/// in the middle owns the keyboard exactly as a preview does: both are views
/// the terminal was replaced by.
#[gpui_kit::test]
fn hiding_the_panels_leaves_the_keyboard_where_the_view_left_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let checkout = fixture.checkout.clone();
    fixture.view.update(cx, |app, cx| {
        app.diff_pane.open_diff = Some((checkout.clone(), None));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // Nothing holds the keyboard, so anything focused afterwards was put
        // there by the button.
        window.blur(cx);
        window.click("toggle-panels", cx);
        assert!(
            !fixture
                .view
                .read_with(cx, |app, _| app.navigation.panels_visible),
            "the button did not hide the panels"
        );
        assert!(
            !fixture.view.read_with(cx, |app, cx| app
                .terminal()
                .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window))),
            "hiding the panels took the keyboard off the change set"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.diff_pane.open_diff, Some((checkout, None)));
    });
    dispose(&fixture, cx);
}

/// A worktree's path is not a column beside its name: the column was cut to
/// fit, and the path is the thing a person copies into a terminal. It is what
/// the row says when the pointer rests on it.
#[gpui_kit::test]
fn a_worktree_row_names_its_path_after_the_pointer_rests_on_it(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .checkout(&fixture.checkout)
            .unwrap()
            .path
            .clone()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("worktree-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let row = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("crumb-menu-hint-0").is_none(),
                "the path is still a column beside the name"
            );
            window.find("crumb-menu-row-0").bounds()
        })
        .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        pointer_move(window, row.center(), None, cx);
        window.render_frame(cx);
        assert!(
            window.try_find("tooltip").is_none(),
            "the row answered a pointer that had not rested on it"
        );
    })
    .unwrap();

    cx.executor().advance_clock(SHOW_DELAY);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("tooltip").is_some(),
            "the row waited and named nothing: {path}"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(
            app.frame.tooltips.read(cx).resting_text(),
            Some(path.as_str()),
            "the row did not name its path"
        );
    });

    close(&fixture, cx);
}

/// A worktree on a branch long enough to need shortening, added to the same
/// repository the fixture opened.
fn add_branch(fixture: &GitFixture, branch: &str, select: bool, cx: &mut TestAppContext) -> String {
    let repo = fixture.view.read_with(cx, |app, _| {
        app.navigation
            .repos
            .iter()
            .find(|repo| repo.id == fixture.repo_id)
            .unwrap()
            .clone()
    });
    let task = format!("titlebar-{}", NEXT_SESSION.fetch_add(1, Ordering::Relaxed));
    let opened = navigation::create_worktree(&repo, &task, branch, "").unwrap();
    let target = opened.checkout_id.clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, _| app.navigation.merge(opened, select));
        window.render_frame(cx);
    })
    .unwrap();
    target
}
