use super::*;
use crate::app::sidebar_tests::{
    add_worktree, close, commit_all, open_git, read_status, GitFixture,
};
use crate::inspector::{sticky_ancestors, tree_window, within, Ancestor, TreeRow};
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{point, px, TestAppContext};
use muster_core::files::FileEntry;
use muster_core::navigation::DiffOrigin;
use std::rc::Rc;
use std::sync::Arc;

/// The reading of the document on screen, as its own words.
///
/// Which is what a picture that cannot be drawn falls back to, and what a
/// selection of the reading copies.
fn reading(fixture: &GitFixture, cx: &mut TestAppContext) -> String {
    fixture.view.read_with(cx, |app, cx| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.reading.clone())
            .and_then(|reading| match reading {
                crate::document::Reading::Markdown(preview) => Some(preview),
                crate::document::Reading::Picture { .. } => None,
                crate::document::Reading::Table { .. } => None,
            })
            .map(|preview| {
                preview.read_with(cx, |preview, _| preview.rendered_text().as_str().to_owned())
            })
            .expect("a rendered Markdown document")
    })
}

/// Draw the window until the element with this id is on screen, running the
/// workers each frame waits on. Whether it ever appears is the answer.
fn draw_until(fixture: &GitFixture, cx: &mut TestAppContext, id: &str) -> bool {
    let id = id.to_owned();
    for _ in 0..32 {
        cx.run_until_parked();
        let drawn = cx
            .update_window(fixture.handle, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id.clone()).is_some()
            })
            .unwrap();
        if drawn {
            return true;
        }
    }
    false
}

#[gpui_kit::test]
async fn collapsed_folders_hide_cached_children_loading_and_errors(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, _| {
            let key = |path: &str| (fixture.checkout.clone(), path.to_owned());
            let entries = std::collections::HashMap::from([
                (key(""), vec![FileEntry { name: "folder".into(), path: "folder".into(), directory: true }]),
                (key("folder"), vec![FileEntry { name: "child".into(), path: "folder/child".into(), directory: false }]),
            ]);
            let expanded = std::collections::HashSet::new();
            for state in 0..3 {
                let loading = if state == 1 { std::collections::HashSet::from([key("folder")]) } else { Default::default() };
                let errors = if state == 2 { std::collections::HashMap::from([(key("folder"), "Failed listing".into())]) } else { Default::default() };
                let tree = crate::inspector::prepare_tree(&crate::inspector::TreeSource {
                    checkout: &fixture.checkout, entries: &entries, loading: &loading,
                    errors: &errors, expanded: &expanded, statuses: None,
                }, &mut app.files_panel.measured_widths, window, 280.);
                assert_eq!(tree.rows.len(), 1, "collapsed folder, cached state {state}");
                assert!(matches!(&tree.rows[0], TreeRow::Entry { entry, depth: 0, .. } if entry.path == "folder"));
            }
        });
    }).unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn membership_removal_prunes_status_and_index_even_during_a_sweep(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .status_index
            .contains_key(&fixture.checkout)
    })
    .await;
    fixture.view.update(cx, |app, cx| {
        let status = app.files_panel.git_status[&fixture.checkout].clone();
        let index = app.files_panel.status_index[&fixture.checkout].clone();
        app.files_panel.git_status.insert("removed".into(), status);
        app.files_panel.status_index.insert("removed".into(), index);
        app.files_panel
            .git_status_request
            .insert("removed".into(), 42);
        app.files_panel
            .git_status_errors
            .insert("removed".into(), "failed".into());
        app.files_panel.diff_refresh_running = true;
        app.refresh_diff_totals(cx);
        assert!(!app.files_panel.git_status.contains_key("removed"));
        assert!(!app.files_panel.status_index.contains_key("removed"));
        assert!(!app.files_panel.git_status_request.contains_key("removed"));
        assert!(!app.files_panel.git_status_errors.contains_key("removed"));
        assert!(app.files_panel.git_status.contains_key(&fixture.checkout));
        assert!(app.files_panel.status_index.contains_key(&fixture.checkout));
        app.navigation.repos.clear();
        app.refresh_diff_totals(cx);
        assert!(app.files_panel.git_status.is_empty());
        assert!(app.files_panel.status_index.is_empty());
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
fn checkout_release_invalidates_only_its_own_diff_reads(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, _| {
        let removed = ("gone".to_owned(), "file.rs".to_owned());
        let retained = (fixture.checkout.clone(), "file.rs".to_owned());
        let files = &mut app.files_panel;
        for key in [&removed, &retained] {
            files.git_diff_request.insert(key.clone(), 124);
            files
                .git_diff_errors
                .insert(key.clone(), "unavailable".into());
        }
        files.release_checkout(&removed.0);
        assert!(!files.git_diff_request.contains_key(&removed));
        assert!(!files.git_diff_errors.contains_key(&removed));
        assert_eq!(files.git_diff_request.get(&retained), Some(&124));
        assert!(files.git_diff_errors.contains_key(&retained));
    });
    close(&fixture, cx);
}

#[test]
fn change_status_keeps_uncommon_git_codes_visible() {
    for status in ["R", "C", "T", "??", "!!", "X"] {
        assert_eq!(crate::inspector::change_marker(status), status);
    }
    assert_eq!(crate::inspector::file_marker("R "), "");
    assert_eq!(crate::inspector::file_marker("??"), "");
}

/// A row wears the icon its own name and kind resolve to, in a box the row's metrics already
/// name: 14 pixels, the size the whole inspector draws its icons at.
///
/// This is the row that used to wear one folder glyph for every directory and one page glyph for
/// every file, so the assertion is that the two names resolve to two different drawings rather
/// than that an icon is present.
#[gpui_kit::test]
async fn a_file_row_wears_the_icon_its_own_name_resolves_to(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("docs")).unwrap();
    std::fs::write(fixture.root.join("main.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == "main.rs"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let file = window.find("file-icon-main.rs");
        let folder = window.find("file-icon-docs");
        assert!(file.visible(), "a file row wears an icon");
        assert!(folder.visible(), "a directory row wears an icon too");
        assert_eq!(file.bounds().size.width, px(14.));
        assert_eq!(folder.bounds().size.height, px(14.));
    })
    .unwrap();
    close(&fixture, cx);
}

/// Opening a folder opens it inside the tree that is already open, and not instead of it.
///
/// The defect this pins: a listing arriving cleared every other expansion in the same
/// checkout, so opening a folder two levels down collapsed everything above it and the
/// subtree being walked vanished the instant its child finished loading. One level was
/// never enough to show it, which is why it survived a click-through.
#[gpui_kit::test]
async fn opening_a_nested_folder_keeps_the_folders_above_it_open(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("outer/inner")).unwrap();
    std::fs::write(fixture.root.join("outer/inner/deep.txt"), "content").unwrap();
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    for path in ["outer", "outer/inner"] {
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            let view = fixture.view.read(cx);
            view.files_panel.file_entries.contains_key(&key(""))
                || view.files_panel.file_entries.contains_key(&key(path))
        })
        .await;
        let control = gpui_kit::ElementId::from(format!("file-control:{path}"));
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(control, cx);
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .file_entries
                .contains_key(&key(path))
        })
        .await;
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let (outer, opened) = fixture.view.read_with(cx, |app, _| {
                (
                    app.files_panel.expanded_files.contains(&key("outer")),
                    app.files_panel.expanded_files.contains(&key(path)),
                )
            });
            assert!(outer, "outer stays open whatever happens below it");
            assert!(opened, "{path} is the folder just opened");
        })
        .unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find("file-control:outer/inner/deep.txt")
                .is_some(),
            "the grandchild is on screen: the tree above it did not collapse"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// Collapsing a directory forgets the whole subtree, not just the directory.
///
/// Everything under a closed folder is unreachable by definition: leaving the
/// descendants expanded and their listings resident is what made a tree walked
/// wide and closed again stay in memory, and what made it come back open. The
/// prefix has to carry the separator, so `src-tauri` survives closing `src`.
#[gpui_kit::test]
async fn collapsing_a_folder_forgets_everything_under_it(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("outer/inner")).unwrap();
    std::fs::write(fixture.root.join("outer/inner/deep.txt"), "content").unwrap();
    std::fs::create_dir_all(fixture.root.join("src-tauri")).unwrap();
    std::fs::write(fixture.root.join("src-tauri/kept.txt"), "content").unwrap();
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&key(""))
            .is_some_and(|entries| entries.len() == 2)
    })
    .await;
    for path in ["outer", "outer/inner", "src-tauri"] {
        let control = gpui_kit::ElementId::from(format!("file-control:{path}"));
        cx.update_window(fixture.handle, |_, window, cx| {
            // Two frames: the first lands the listing that made this row exist, the
            // second is the one that has it.
            window.render_frame(cx);
            window.render_frame(cx);
            window.click(control, cx);
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .file_entries
                .contains_key(&key(path))
        })
        .await;
    }

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let close = gpui_kit::ElementId::from("file-control:outer");
        window.click(close, cx);
    })
    .unwrap();
    let checkout = fixture.checkout.clone();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.read_with(cx, |app, _| {
            let under =
                |(owner, path): &(String, String)| owner == &checkout && within(path, "outer");
            let open: Vec<&String> = app
                .files_panel
                .expanded_files
                .iter()
                .filter(|e| under(e))
                .map(|(_, p)| p)
                .collect();
            let resident: Vec<&String> = app
                .files_panel
                .file_entries
                .keys()
                .filter(|e| under(e))
                .map(|(_, p)| p)
                .collect();
            assert!(open.is_empty(), "nothing under it stays open: {open:?}");
            assert!(
                resident.is_empty(),
                "nothing under it stays resident: {resident:?}"
            );
            assert!(
                app.files_panel
                    .expanded_files
                    .contains(&(checkout.clone(), "src-tauri".into())),
                "a sibling whose name merely starts the same is not under it"
            );
            assert!(app
                .files_panel
                .file_entries
                .contains_key(&(checkout.clone(), "src-tauri".into())));
        });
    })
    .unwrap();
    close(&fixture, cx);
}

/// A folder that is still answering says so inside the tree, and the rows around it
/// stay where they were.
///
/// The note used to be drawn below the list, where its height came out of the list's
/// box: opening a folder shrank the tree by one row and moved everything under it.
/// A note is now a row like any other, at the depth its children would have been.
#[gpui_kit::test]
async fn a_folder_that_is_still_loading_says_so_in_place(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("outer")).unwrap();
    std::fs::write(fixture.root.join("twin.txt"), "x").unwrap();
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .contains_key(&key(""))
    })
    .await;

    // Mark the folder as answering without letting it answer: this is the instant a
    // person spends looking at a folder, which is when a moving tree is noticed.
    fixture.view.update(cx, |app, cx| {
        app.files_panel.expanded_files.insert(key("outer"));
        app.files_panel.file_loading.insert(key("outer"));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let before = window.find("file-icon-outer").bounds().origin.y;
        assert!(
            window.find("file-note-outer-text").visible(),
            "the folder says so in the tree"
        );
        assert_eq!(
            window.find("retry-list-outer").label(),
            Some("Retry listing outer"),
            "a note offers the one thing that can be done about it, and names what it reads"
        );
        assert_eq!(
            before,
            window.find("file-icon-outer").bounds().origin.y,
            "the folder's own row did not move"
        );
        assert!(
            window.try_find("file-icon-outer/anything").is_none(),
            "a folder that has not answered has no children yet"
        );
    })
    .unwrap();

    // The rows after it keep their place: nothing below the list changed height.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("file-icon-twin.txt").visible());
        assert!(
            window.find("file-icon-twin.txt").bounds().origin.y
                > window.find("file-note-outer-text").bounds().origin.y,
            "the note is in the order of the tree, not appended under it"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// Legacy's fixture: two folders open over eighty files, which is the shape its own
/// sticky test builds.
///
/// The entries are collected first and the rows borrow them, which is how the tree
/// itself is walked: a tree of ten thousand rows must not own ten thousand copies of
/// its listings to be asked what is stacked at some row of it.
fn legacy_tree<'a>(files: usize, entries: &'a mut Vec<FileEntry>) -> Vec<TreeRow<'a>> {
    let chain: Rc<[Ancestor]> = vec![
        Ancestor {
            path: "src".into(),
            name: "src".into(),
            depth: 0,
            index: 0,
        },
        Ancestor {
            path: "src/nested".into(),
            name: "nested".into(),
            depth: 1,
            index: 1,
        },
    ]
    .into();
    entries.push(entry_at("src", 0, true));
    entries.push(entry_at("nested", 1, true));
    for index in 0..files {
        entries.push(entry_at(&format!("f{index}"), 2, false));
    }
    let entries: &'a [FileEntry] = entries;
    let mut rows = vec![
        TreeRow::Entry {
            entry: &entries[0],
            depth: 0,
            ancestors: vec![chain[0].clone()].into(),
        },
        TreeRow::Entry {
            entry: &entries[1],
            depth: 1,
            ancestors: chain.clone(),
        },
    ];
    rows.extend(entries[2..].iter().map(|entry| TreeRow::Entry {
        entry,
        depth: 2,
        ancestors: chain.clone(),
    }));
    rows
}

/// What the stack hides is measured from the row on screen on every pass, and not from the
/// row the last pass reached.
///
/// The defect this pins: measured from the row the last pass reached, the walk keeps
/// stepping down the tree and answers with the chain of whatever row it stops on — which
/// for a tree that ends in a file at its root, as most listings do, is no folders at all.
/// A tree deep enough to need a stack is walked all the way to that last row, so the stack
/// it needs is the one that never appeared.
#[test]
fn a_narrowing_chain_is_stacked_from_the_row_on_screen() {
    let mut entries = Vec::new();
    // The shape of a listing: a folder open at the root, one open inside it, files
    // under that, and then a file at the root again — which carries no folder.
    let root: Rc<[Ancestor]> = vec![Ancestor {
        path: "a".into(),
        name: "a".into(),
        depth: 0,
        index: 0,
    }]
    .into();
    let nested: Rc<[Ancestor]> = vec![
        Ancestor {
            path: "a".into(),
            name: "a".into(),
            depth: 0,
            index: 0,
        },
        Ancestor {
            path: "a/b".into(),
            name: "b".into(),
            depth: 1,
            index: 1,
        },
    ]
    .into();
    entries.push(entry_at("a", 0, true));
    entries.push(entry_at("b", 1, true));
    for index in 0..40 {
        entries.push(entry_at(&format!("f{index}"), 2, false));
    }
    entries.push(entry_at("loose.txt", 0, false));
    let entries: &[FileEntry] = &entries;
    let mut rows = vec![
        TreeRow::Entry {
            entry: &entries[0],
            depth: 0,
            ancestors: root.clone(),
        },
        TreeRow::Entry {
            entry: &entries[1],
            depth: 1,
            ancestors: nested.clone(),
        },
    ];
    rows.extend(entries[2..42].iter().map(|entry| TreeRow::Entry {
        entry,
        depth: 2,
        ancestors: nested.clone(),
    }));
    rows.push(TreeRow::Entry {
        entry: &entries[42],
        depth: 0,
        ancestors: Rc::from(Vec::new()),
    });
    // Every row under `b` names the two folders it is in: the answer is the chain
    // of the row on screen. The last few rows of the tree are left out because a
    // row whose own step lands on the last row answers with that row's chain —
    // Legacy reads `stacks[min(top, rows.length) - 1]`, and its arithmetic is
    // being kept whole.
    for top in 3..39 {
        assert_eq!(
            names(&rows, top, 8),
            ["a", "b"],
            "the stack at row {top} is the chain of the row on screen"
        );
    }
}

fn names(rows: &[TreeRow<'_>], top: usize, stack: usize) -> Vec<String> {
    sticky_ancestors(rows, top, stack)
        .into_iter()
        .map(|ancestor| ancestor.name)
        .collect()
}

/// The rule is Legacy's, so it is pinned against Legacy's own cases.
#[test]
fn the_folder_stack_is_the_rule_legacy_pins() {
    let mut entries = Vec::new();
    let tree = legacy_tree(80, &mut entries);
    // At the top of the tree the row on screen is the folder itself: nothing to stack.
    assert_eq!(names(&tree, 0, 8), Vec::<String>::new());
    // Everywhere else the chain above the row is the stack, and the folders the stack
    // covers are not repeated in it — the row they are drawn on is still on screen.
    assert_eq!(names(&tree, 1, 8), ["src", "nested"]);
    assert_eq!(names(&tree, 40, 8), ["src", "nested"]);
    // Past the end of the tree, the chain of the last row is what is left.
    assert_eq!(names(&tree, 10_000, 8), ["src", "nested"]);
    // Trimmed to what the panel holds, keeping the folders nearest the row.
    assert_eq!(names(&tree, 40, 1), ["nested"]);
}

/// A tree of ten thousand rows must not cost a scan to stack. The chain is carried on the
/// row, so the answer is the same whatever the tree's size — which is the whole reason it
/// is carried rather than looked up.
#[test]
fn a_wide_tree_stacks_the_same_way_a_narrow_one_does() {
    let mut narrow_entries = Vec::new();
    let narrow = legacy_tree(2, &mut narrow_entries);
    let mut wide_entries = Vec::new();
    let wide = legacy_tree(10_000, &mut wide_entries);
    for top in [0, 1, 2, 3, 9, 500, 10_000] {
        assert_eq!(
            names(&wide, top, 8),
            names(&narrow, top.min(narrow.len()), 8),
            "the size of the tree must not change what is stacked at row {top}"
        );
    }
}

/// A folder that has not answered has no chain: a note stands where its children would be
/// and must not put its parent folders into the stack a second time.
#[test]
fn a_note_does_not_carry_a_chain() {
    let chain: Rc<[Ancestor]> = vec![Ancestor {
        path: "src".into(),
        name: "src".into(),
        depth: 0,
        index: 0,
    }]
    .into();
    let entries = [entry_at("src", 0, true)];
    let rows = vec![
        TreeRow::Entry {
            entry: &entries[0],
            depth: 0,
            ancestors: chain.clone(),
        },
        TreeRow::Note {
            path: "src",
            message: "Loading folder…",
            depth: 1,
            ancestors: chain,
        },
    ];
    assert_eq!(names(&rows, 2, 8), ["src"]);
    assert_eq!(names(&rows, 1, 8), ["src"]);
}

async fn open_nested_tree(
    cx: &mut TestAppContext,
    names: impl IntoIterator<Item = String>,
) -> GitFixture {
    let fixture = open_git(cx);
    let nested = fixture.root.join("src/nested");
    std::fs::create_dir_all(&nested).unwrap();
    for name in names {
        std::fs::write(nested.join(name), "x").unwrap();
    }
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .contains_key(&key(""))
    })
    .await;
    for path in ["src", "src/nested"] {
        let control = gpui_kit::ElementId::from(format!("file-control:{path}"));
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.click(control, cx);
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .file_entries
                .contains_key(&key(path))
        })
        .await;
    }

    fixture
}

#[gpui_kit::test]
async fn a_tall_files_panel_paints_the_full_viewport_after_scrolling_and_reopening(
    cx: &mut TestAppContext,
) {
    let fixture = open_nested_tree(cx, (0..320).map(|i| format!("f{i:03}.txt"))).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(gpui_kit::size(px(1100.), px(2280.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let scroll = fixture.view.read(cx).frame.files_scroll.clone();
        let before = fixture.view.read(cx).files_panel.next_file_request;
        assert!(scroll.bounds().size.height > px(2000.));
        assert!(window.find("file-control:src/nested/f072.txt").visible());
        window.scroll(
            "inspector-panel",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), -px(2600.))),
            cx,
        );
        window.render_frame(cx);
        window.render_frame(cx);
        let offset = scroll.offset();
        assert!(offset.y < -px(2000.));
        let row = ((-offset.y.as_f32()) / crate::theme::compact::ROW_HEIGHT).floor() as usize + 70;
        let id = format!("file-control:src/nested/f{row:03}.txt");
        assert!(window.find(id.clone()).visible());
        for _ in 0..2 {
            fixture
                .view
                .update(cx, |app, cx| app.toggle_panels(window, cx));
            window.render_frame(cx);
        }
        window.render_frame(cx);
        assert_eq!(scroll.offset(), offset);
        assert!(window.find(id).visible());
        assert_eq!(fixture.view.read(cx).files_panel.next_file_request, before);
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn scrolling_an_expanded_tree_on_both_axes_reuses_loaded_data(cx: &mut TestAppContext) {
    use gpui_kit::ScrollDelta;

    // The widest row starts outside the 64-row render window.
    let wide = "z-a-file-name-that-is-much-wider-than-the-inspector-panel.txt";
    let names = (0..96)
        .map(|i| format!("f{i:02}.txt"))
        .chain([wide.to_owned()]);
    let fixture = open_nested_tree(cx, names).await;
    let last = format!("file-name-src/nested/{wide}");
    cx.run_until_parked();

    // The request generations also catch reads that finish between frames.
    let requests = |cx: &mut TestAppContext| {
        fixture.view.read_with(cx, |app, _| {
            (
                app.files_panel.next_file_request,
                app.files_panel.git_status_request[&fixture.checkout],
                app.document_pane.document_request,
            )
        })
    };
    let before = requests(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let scroll = fixture.view.read(cx).frame.files_scroll.clone();
        let extent = scroll.max_offset();
        assert!(extent.x > px(0.));
        for _ in 0..2 {
            assert!(window.try_find(last.clone()).is_none());
            window.scroll(
                "inspector-panel",
                ScrollDelta::Pixels(point(px(0.), -extent.y)),
                cx,
            );
            window.render_frame(cx);
            assert!(window.find("file-stack-name-src/nested").visible());
            assert!(window.try_find("file-control:src").is_none());
            let left = window.find(last.clone()).bounds().origin.x;
            assert_eq!(scroll.max_offset().x, extent.x);

            window.scroll(
                "inspector-panel",
                ScrollDelta::Pixels(point(-extent.x, px(0.))),
                cx,
            );
            window.render_frame(cx);
            assert!(window.find(last.clone()).bounds().origin.x < left);
            assert!(window.find("file-stack-name-src/nested").visible());

            window.scroll(
                "inspector-panel",
                ScrollDelta::Pixels(point(extent.x, px(0.))),
                cx,
            );
            window.scroll(
                "inspector-panel",
                ScrollDelta::Pixels(point(px(0.), extent.y)),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(scroll.offset(), point(px(0.), px(0.)));
            assert!(window.try_find("file-stack").is_none());
        }
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(requests(cx), before, "scrolling issued a new read");
    close(&fixture, cx);
}

/// The stack is drawn over the tree when the tree is scrolled, and clicking a folder in
/// it brings that folder back into view.
#[gpui_kit::test]
async fn the_folder_stack_appears_over_a_scrolled_tree(cx: &mut TestAppContext) {
    let fixture = open_nested_tree(cx, (0..40).map(|i| format!("f{i:02}.txt"))).await;

    // At the top of the tree there is nothing stacked: the row on screen is the folder.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("file-stack").is_none(),
            "a tree at the top of itself has nothing to stack"
        );
    })
    .unwrap();

    cx.update(|cx| {
        fixture.view.update(cx, |app, _| {
            app.frame
                .files_scroll
                .set_offset(gpui_kit::point(px(0.), px(-30. * 26.)))
        })
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let stack = window.find("file-stack");
        assert!(
            stack.visible(),
            "a scrolled tree names the folders it is inside"
        );
        assert!(window.try_find("file-stack-name-src").is_some());
        assert!(window.try_find("file-stack-name-src/nested").is_some());
        assert_eq!(
            window.find("file-stack-fold:src/nested").label(),
            Some("Collapse nested"),
            "a stacked folder closes from the stack too"
        );
        assert_eq!(
            stack.bounds().size.height,
            px(26. * 2.),
            "the stack is as tall as the folders in it, and no taller"
        );
        assert!(
            window.find("file-icon-src").bounds().origin.y < stack.bounds().origin.y,
            "the folders it names have scrolled above the tree: that is why it is there"
        );
        // A stacked folder is the tree's own row, columns and all: its name
        // starting where the tree starts that folder's name, one 14px step in
        // for its depth. A stack drawn to any other shape is a legend above the
        // tree rather than the tree's rows carried.
        assert_eq!(
            window.find("file-stack-name-src/nested").bounds().origin.x - stack.bounds().origin.x,
            px(8. + 14. + 16. + 7. + 14. + 7.),
            "its name sits on the same column the tree draws it on"
        );
    })
    .unwrap();

    // Clicking one brings the tree back to where that folder's own row is. It is the
    // name that is clicked, not a separate button on the right of the row: the name is
    // what Legacy makes the way back, and it is the only part of a stacked row a
    // pointer is ever resting on.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("file-stack-name-src/nested", cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            fixture.view.read(cx).frame.files_scroll.offset().y,
            px(0.),
            "clicking a stacked folder brings it back to the top of the tree"
        );
        assert!(
            window.try_find("file-stack").is_none(),
            "back at the top, and the stack has gone with it"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A stacked folder answers for itself, and not for the row it is drawn over.
///
/// The defect this pins: the stack was drawn over the rows it names and had no hitbox
/// of its own, so a click on a stacked folder's name went through it to the tree row
/// hidden underneath. Measured, it opened `src/nested/f12.txt` — a file whose own row
/// sat at y = -207, above the top of the tree and nowhere near the pointer.
#[gpui_kit::test]
async fn a_stacked_folder_keeps_its_own_click(cx: &mut TestAppContext) {
    let fixture = open_nested_tree(cx, (0..40).map(|i| format!("f{i:02}.txt"))).await;
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());
    cx.update(|cx| {
        fixture
            .view
            .read(cx)
            .frame
            .files_scroll
            .set_offset(gpui_kit::point(px(0.), px(-30. * 26.)))
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        // The row the stack is drawn over, and where it sits: a click on the
        // stacked name lands on this row's box, which is the whole defect.
        // Which row that is follows the tree's own box, so it is looked for
        // rather than named: the stack covers the top of the tree, and the
        // tree's height is not a number this test may hold.
        let stack = window.find("file-stack-name-src/nested").bounds();
        let hidden = (0..40)
            .filter_map(|index| {
                window
                    .try_find(format!("file-slot-src/nested/f{index:02}.txt"))
                    .map(|slot| slot.bounds())
            })
            .find(|slot| stack.origin.y < slot.bottom() && stack.bottom() > slot.origin.y);
        assert!(
            hidden.is_some(),
            "the stacked name is drawn over no tree row at all"
        );
        window.click("file-stack-name-src/nested", cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.read(|cx| {
        let app = fixture.view.read(cx);
        assert!(
            app.files_panel.selected_file.is_empty(),
            "a stacked folder is not a file row: the row underneath it was never clicked"
        );
        assert_eq!(
            app.frame.files_scroll.offset().y,
            px(0.),
            "and the click brought the folder to the top of the tree instead"
        );
    });

    // And its fold is the other gesture: it closes the folder, and it does not
    // also scroll, because a stacked row that answered both would close the
    // folder and then bring it straight back into view.
    cx.update(|cx| {
        fixture
            .view
            .read(cx)
            .frame
            .files_scroll
            .set_offset(gpui_kit::point(px(0.), px(-30. * 26.)))
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click("file-stack-fold:src", cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.read(|cx| {
        let app = fixture.view.read(cx);
        assert!(
            !app.files_panel.expanded_files.contains(&key("src")),
            "a stacked folder closes from the stack"
        );
        assert!(
            !app.files_panel
                .file_entries
                .contains_key(&key("src/nested")),
            "and a closed folder forgets what was under it"
        );
    });
    close(&fixture, cx);
}

/// The window is Legacy's: a fixed number of rows with a few spare, and the tree's real
/// height accounted for as space above and below so the scrollbar is the tree's.
#[test]
fn the_window_covers_the_tree_and_leaves_the_rest_as_space() {
    let (tall, above, below) = tree_window(1_000, 500, px(2_601.));
    assert_eq!(tall, 490..612);
    assert_eq!(above + below + tall.len() as f32 * 26., 1_000. * 26.);
    let (drawn, above, below) = tree_window(40, 0, px(900.));
    assert_eq!(
        drawn,
        0..40,
        "a tree smaller than the window is built whole"
    );
    assert_eq!((above, below), (0., 0.), "and it needs no space around it");

    let (drawn, above, below) = tree_window(1_000, 500, px(900.));
    assert_eq!(drawn.len(), 64);
    assert_eq!(
        above,
        490. * 26.,
        "the rows above the window are still there to scroll"
    );
    assert_eq!(
        below,
        (1_000 - 554) as f32 * 26.,
        "and so are the ones below"
    );
    assert_eq!(above + below + drawn.len() as f32 * 26., 1_000. * 26.);

    // Near the top the spare rows are spent on what is above, and near the bottom the
    // window stops short rather than running past the end of the tree.
    let (drawn, above, _) = tree_window(1_000, 3, px(900.));
    assert_eq!(drawn, 0..64);
    assert_eq!(above, 0.);
    let (drawn, _, below) = tree_window(1_000, 999, px(900.));
    assert_eq!(drawn, 936..1_000);
    assert_eq!(below, 0.);
}

/// Every row of the tree is the height the tree says it is, whatever the tree's size.
///
/// The rows live in a flex column inside a scroller, and a flex column will shrink its
/// children to fit if it can. It could: the rows then stood 21 pixels apart instead of
/// 26, and the tree scrolled by less than it claimed.
#[gpui_kit::test]
async fn rows_keep_the_height_the_tree_scrolls_by(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for index in 0..60 {
        std::fs::write(fixture.root.join(format!("f{index:03}.txt")), "x").unwrap();
    }
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&key(""))
            .is_some_and(|entries| entries.len() == 60)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let first = window.find("file-icon-f000.txt").bounds().origin.y;
        let tenth = window.find("file-icon-f009.txt").bounds().origin.y;
        assert_eq!(
            tenth - first,
            px(9. * 26.),
            "nine rows apart is nine rows of the tree's own height"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// Two rows that agree about Git keep their own identity.
///
/// An element id names an element for the whole window, so an id built from the
/// status or a count alone would be worn by every row that agrees with it. Two
/// files modified the same way are the ordinary case, so this is the case.
#[gpui_kit::test]
async fn rows_agreeing_about_git_keep_distinct_identities(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(fixture.root.join(name), "tracked\n").unwrap();
    }
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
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
        "add files",
    ]);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(fixture.root.join(name), "changed\n").unwrap();
    }
    fixture.view.update(cx, |app, cx| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.request_git_status(&fixture.checkout, cx);
        cx.notify();
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| status.files.len() == 2)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        for name in ["one.txt", "two.txt"] {
            assert!(
                window.find(format!("row-{name}-status")).visible(),
                "{name} keeps its own status"
            );
            assert!(
                window.find(format!("row-{name}-add")).visible(),
                "{name} keeps its own counts"
            );
        }
    })
    .unwrap();
    close(&fixture, cx);
}

/// A row's marker is the answer the window indexed when it read that path, and the
/// answer after that is the one the row wears.
///
/// The index the tree reads is built once per status read rather than once per
/// render, so what this pins is the other half of that: a second read has to
/// replace it, and a path the second read no longer mentions has to lose the
/// marker rather than keep the one it was given.
#[gpui_kit::test]
async fn a_second_status_read_replaces_what_the_rows_wear(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(fixture.root.join(name), "tracked\n").unwrap();
    }
    commit_all(&fixture.root, "tracked");
    let listing = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                app.files_panel
                    .file_entries
                    .remove(&(fixture.checkout.clone(), String::new()));
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                app.request_directory(repo, checkout, String::new(), window, cx);
            })
        })
        .unwrap();
    };
    // The window opened before these files existed, so its first listing is the one
    // it took then; ask again the way a reader opening a folder does.
    listing(cx);
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| entries.len() == 2)
    })
    .await;

    std::fs::write(fixture.root.join("one.txt"), "changed\n").unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .status_index
            .get(&fixture.checkout)
            .is_some_and(|index| index.contains_key("one.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("row-one.txt-status").visible(),
            "the changed file wears its marker"
        );
        assert!(
            window.try_find("row-two.txt-status").is_none(),
            "a file Git said nothing about wears none"
        );
    })
    .unwrap();

    // The other way round: the answer this read gives is not the answer the last
    // one gave, for either file.
    std::fs::write(fixture.root.join("one.txt"), "tracked\n").unwrap();
    std::fs::write(fixture.root.join("two.txt"), "changed\n").unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .status_index
            .get(&fixture.checkout)
            .is_some_and(|index| index.contains_key("two.txt") && !index.contains_key("one.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("row-two.txt-status").visible(),
            "the file this read changed wears its marker"
        );
        assert!(
            window.try_find("row-one.txt-status").is_none(),
            "a file this read no longer mentions has lost the marker the last one gave it"
        );
        assert!(
            window.find("row-two.txt-add").visible(),
            "and its counts came with it"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A checkout's failures are keyed by `(checkout, path)`, which is what keeps one
/// checkout's note out of another checkout's tree.
///
/// The tree reads the window's own map rather than a copy narrowed to this
/// checkout, so this is the check on that: the whole `(checkout, path)` is the key,
/// and a note that belongs to another checkout must not appear here.
#[gpui_kit::test]
async fn a_failure_in_another_checkout_is_not_a_note_in_this_tree(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("docs")).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
        app.files_panel.file_entries.insert(
            (fixture.checkout.clone(), String::new()),
            vec![FileEntry {
                name: "docs".into(),
                path: "docs".into(),
                directory: true,
            }],
        );
        app.files_panel
            .expanded_files
            .insert((fixture.checkout.clone(), "docs".into()));
        // The same directory, in another checkout, failed to be read.
        app.files_panel.file_errors.insert(
            ("another-checkout".to_owned(), "docs".into()),
            "Permission denied (os error 13)".into(),
        );
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("file-control:docs").visible(),
            "the folder is a row"
        );
        assert!(
            window.try_find("file-note-docs").is_none(),
            "another checkout's failure is not a note in this tree"
        );
        assert!(
            window.try_find("file-note-docs-text").is_none(),
            "and it is not a note drawn anywhere else either"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A row wears the answer read for its own checkout, and a checkout read with
/// nothing changed wears no answer at all.
///
/// Two checkouts of one repository hold the same path, so an index keyed by path
/// rather than by `(checkout, path)` would give them the same row and the same
/// marker: this is the check on which of the two it is.
#[gpui_kit::test]
async fn a_status_read_for_one_checkout_does_not_reach_another_checkouts_rows(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("shared.txt"), "tracked\n").unwrap();
    commit_all(&fixture.root, "tracked");
    let (worktree, _path) = add_worktree(&fixture, cx);
    // Changed in the checkout the window opened with, and nowhere else.
    std::fs::write(fixture.root.join("shared.txt"), "changed\n").unwrap();
    for checkout in [fixture.checkout.clone(), worktree.clone()] {
        fixture
            .view
            .update(cx, |app, cx| app.request_git_status(&checkout, cx));
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .status_index
                .contains_key(&checkout)
        })
        .await;
    }
    // The window opened before this file existed, so its first listing is the one
    // it took then; ask again the way a reader opening a folder does.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == "shared.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("row-shared.txt-status").visible(),
            "the checkout that changed this path wears its marker"
        );
    })
    .unwrap();

    // The same path in the other checkout, read after this one, with nothing
    // changed in it.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("select-checkout-{worktree}"), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(
                fixture
                    .view
                    .read(cx)
                    .navigation
                    .active_checkout
                    .clone()
                    .unwrap(),
                String::new(),
            ))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == "shared.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("file-control:shared.txt").visible(),
            "the other checkout's tree is on screen"
        );
        assert!(
            window.try_find("row-shared.txt-status").is_none(),
            "and the first checkout's marker is not on its row"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
fn files_root_load_and_simultaneous_directory_expansions_keep_independent_results(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("left")).unwrap();
    std::fs::create_dir_all(fixture.root.join("right")).unwrap();
    std::fs::write(fixture.root.join("left/a.txt"), "a").unwrap();
    std::fs::write(fixture.root.join("right/b.txt"), "b").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            // Request through render, which supplies the active window context.
            app.request_directory(repo, checkout, String::new(), window, cx);
            app.files_panel.inspector_tab = InspectorTab::Files;
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            for path in ["left", "right"] {
                app.files_panel
                    .expanded_files
                    .insert((fixture.checkout.clone(), path.into()));
                app.request_directory(repo.clone(), checkout.clone(), path.into(), window, cx);
            }
        })
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.files_panel.file_entries[&(fixture.checkout.clone(), "left".into())]
                .iter()
                .any(|entry| entry.name == "a.txt")
        );
        assert!(
            app.files_panel.file_entries[&(fixture.checkout.clone(), "right".into())]
                .iter()
                .any(|entry| entry.name == "b.txt")
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn folder_activation_keeps_expanded_accessibility_state_in_sync(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("folder")).unwrap();
    std::fs::write(fixture.root.join("folder/file.txt"), "content").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == "folder"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("file-control:folder").expanded(), Some(false));
        window.click("file-control:folder", cx);
        assert_eq!(window.find("file-control:folder").expanded(), Some(true));
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), "folder".into()))
            .is_some_and(|entries| entries.iter().any(|entry| entry.name == "file.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("file-control:folder/file.txt").is_some());
        window.click("file-control:folder", cx);
        assert_eq!(window.find("file-control:folder").expanded(), Some(false));
        assert!(window.try_find("file-control:folder/file.txt").is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn document_request_has_independent_token_and_changes_status_is_available(
    cx: &mut TestAppContext,
) {
    let fixture: GitFixture = open_git(cx);
    fixture.view.update(cx, |app, cx| {
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .contains_key(&fixture.checkout)
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.files_panel.inspector_tab, InspectorTab::Changes);
        assert_eq!(
            app.files_panel.git_status[&fixture.checkout].default_branch,
            "main"
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn changes_open_in_the_center_and_refresh_without_replacing_the_terminal(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "first\n").unwrap();
    let terminal_ids = fixture.view.read_with(cx, |app, _| {
        app.terminals_state
            .terminals
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    });
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), Some("change.txt".into())))
        );
        assert!(app.document_pane.open_document.is_none());
        assert!(
            app.files_panel.git_diff[&(fixture.checkout.clone(), "change.txt".into())]
                .patch
                .contains("+first")
        );
        for id in &terminal_ids {
            assert!(app.terminals_state.terminals.contains_key(id));
        }
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("refresh-changes").is_none(),
            "refresh must not be a permanent extra button"
        );
        assert!(
            window.try_find("all-changes").is_none(),
            "All changes is a view, not a second toolbar action"
        );
        assert_eq!(window.find("item-crumb").label(), Some("change.txt"));
        // The crumb naming a file wears that file's icon, at the crumb's own 12 pixels. A whole
        // change set names no file, so it wears the terminal glyph and has no icon to find.
        let icon = window.find("item-crumb-icon");
        assert!(icon.visible(), "the crumb names a file and wears its icon");
        assert_eq!(icon.bounds().size.width, px(12.));
        window.click("close-diff", cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("item-crumb-icon").is_none(),
            "a terminal names no file and wears the glyph it always wore"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.diff_pane.open_diff.is_none());
        for id in &terminal_ids {
            assert!(app.terminals_state.terminals.contains_key(id));
        }
    });
    std::fs::write(fixture.root.join("change.txt"), "second\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx);
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .get(&(fixture.checkout.clone(), "change.txt".into()))
            .is_some_and(|diff| diff.patch.contains("+second"))
    })
    .await;
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .contains_key(&fixture.checkout)
    })
    .await;
    fixture
        .view
        .update(cx, |app, cx| app.open_changes(&fixture.checkout, None, cx));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("origin-crumb").is_some());
        window.click("collapse-file", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app
            .diff_pane
            .expanded_diffs
            .contains(&(fixture.checkout.clone(), "change.txt".into())));
    });
    close(&fixture, cx);
}

/// The branch a checkout is on, so the commit it holds is the branch's own
/// change and not the working tree's.
fn branch(root: &Path, name: &str) {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(["checkout", "--quiet", "-b", name])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A branch of the repository, with the checkout staying where it is.
///
/// The default branch is the one the primary checkout is on when the repository
/// names no other, so a branch that is only there is not the one the change set
/// is measured from.
fn branch_only(root: &Path, name: &str) {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(["branch", name])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[gpui_kit::test]
fn the_titlebar_can_choose_the_diff_origin(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    branch_only(&fixture.root, "comparison-target");
    let opened = navigation::open_directory(&fixture.root).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.merge(opened, false);
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.open_changes(&fixture.checkout, None, cx);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("inspector-origin-select").is_none());
        assert!(window.try_find("item-crumb").is_none());
        // The base is a crumb of the bar, so it opens the bar's own menu.
        window.click("origin-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.interaction.open_crumb),
        Some(crate::titlebar::Crumb::Origin),
        "the base is a crumb, so it holds the line's one open name"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            window.find("command").visible(),
            "the crumb's menu is the bar's searchable one"
        );
        window.input("comparison-target", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        let target = DiffOrigin::Branch("comparison-target".to_owned());
        assert_eq!(app.diff_pane.diff_origin, target);
        assert_eq!(
            app.interaction.open_crumb, None,
            "confirming a row closes its menu"
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn the_diff_origin_chooser_asks_for_another_change_set(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // A commit the branch holds above its base is the branch's own change, and
    // `git status` says nothing about it.
    branch(&fixture.root, "feature");
    std::fs::write(fixture.root.join("committed.txt"), "committed\n").unwrap();
    commit_all(&fixture.root, "committed");
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();

    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.diff_pane.diff_origin, DiffOrigin::DefaultBranch);
        let files = &app.files_panel.git_status[&fixture.checkout].files;
        assert!(
            files.iter().any(|file| file.path == "committed.txt"),
            "{files:?}"
        );
        assert!(
            files.iter().any(|file| file.path == "dirty.txt"),
            "{files:?}"
        );
    });

    // The chooser is the title bar's own crumb, and what it confirms is the
    // choice rather than the words that name it.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("origin-crumb").is_some());
        window.click("origin-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("On disk", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // The change set is read again against the origin that was chosen.
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| !status.files.iter().any(|file| file.path == "committed.txt"))
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.diff_pane.diff_origin, DiffOrigin::WorkingTree);
        let files = &app.files_panel.git_status[&fixture.checkout].files;
        assert!(
            !files.iter().any(|file| file.path == "committed.txt"),
            "{files:?}"
        );
        assert!(
            files.iter().any(|file| file.path == "dirty.txt"),
            "{files:?}"
        );
    });
    close(&fixture, cx);
}

/// The chooser offers the answers this window has always offered first, and the
/// repository's own branches after them. A row is the branch's own name, with
/// nothing said about it.
#[gpui_kit::test]
async fn the_origin_chooser_offers_the_repositories_branches_after_the_current_rows(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    branch_only(&fixture.root, "feature");
    branch_only(&fixture.root, "another");
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();
    // The repository's own shape is read again, the way the discovery reads it.
    let opened = navigation::open_directory(&fixture.root).unwrap();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        let labels = app
            .diff_origin_choices(&fixture.checkout)
            .iter()
            .map(|choice| choice.label.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            vec![
                "main".to_owned(),
                "Staged".to_owned(),
                "On disk".to_owned(),
                "another".to_owned(),
                "feature".to_owned()
            ]
        );
    });
    close(&fixture, cx);
}

/// A branch absent from this checkout is measured from its default branch, and that
/// effective origin is what the visible diff and review metadata use.
#[gpui_kit::test]
async fn a_missing_named_origin_resolves_to_the_checkout_default(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::Branch("elsewhere".to_owned()), cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| {
                status.requested_origin == DiffOrigin::Branch("elsewhere".to_owned())
            })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.effective_origin(&fixture.checkout),
            DiffOrigin::DefaultBranch
        );
        assert_eq!(
            app.files_panel.git_status[&fixture.checkout].origin,
            DiffOrigin::DefaultBranch
        );
        assert_eq!(
            app.files_panel.git_status[&fixture.checkout].requested_origin,
            DiffOrigin::Branch("elsewhere".to_owned())
        );
    });
    close(&fixture, cx);
}

/// The chooser's menu searches the branches it offers, so a repository with many
/// of them is still readable.
#[gpui_kit::test]
async fn the_origin_chooser_searches_the_branches_it_offers(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    branch_only(&fixture.root, "feature");
    branch_only(&fixture.root, "another");
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();
    let opened = navigation::open_directory(&fixture.root).unwrap();
    fixture
        .view
        .update(cx, |app, _| app.navigation.merge(opened, false));
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("origin-crumb", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        // The menu takes the query, and the row that answers it is the one the
        // query is about.
        window.input("feature", cx);
        window.press("enter", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.diff_origin,
            DiffOrigin::Branch("feature".to_owned())
        );
    });
    close(&fixture, cx);
}

/// The chooser's menu is wider than the crumb that opens it, so a branch name is
/// read in full rather than cut to the crumb's width.
#[gpui_kit::test]
async fn the_origin_chooser_opens_a_menu_wider_than_its_control(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    // The title bar's chooser is a crumb, so its menu is the bar's own panel
    // rather than a menu of its own: the crumb wears the bar's panel width.
    let control = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let control = window.find("origin-crumb").bounds().size.width.as_f32();
            window.click("origin-crumb", cx);
            control
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        let menu = window.find("command").bounds().size.width.as_f32();
        assert!(
            menu > control,
            "the crumb's menu is wider than the crumb: {menu} against {control}"
        );
        // The panel is 288px wide and its own border and 4px inset take 10 of
        // them, which is what Zed's rounded panel costs.
        assert!((276. ..=288.).contains(&menu));
        window.press("escape", cx);
    })
    .unwrap();
    close(&fixture, cx);
}

/// The diff header names both sides; the title bar only shows the selected base.
#[gpui_kit::test]
async fn the_change_set_names_what_it_is_compared(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    branch(&fixture.root, "feature");
    std::fs::write(fixture.root.join("dirty.txt"), "dirty\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_comparison_label(&fixture.checkout),
            "All changes · main ← feature"
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // The title bar's crumb names the base alone; the diff header names both sides.
        assert_eq!(window.find("origin-crumb").label(), Some("main"));
    })
    .unwrap();
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::WorkingTree, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_comparison_label(&fixture.checkout),
            "All changes · On disk"
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("origin-crumb").label(), Some("On disk"));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn context_disclosures_use_the_index_and_keep_review_coordinates(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    let path = "road.txt";
    let text = (1..=240)
        .map(|n| format!("station {n}\n"))
        .collect::<String>();
    let file = fixture.root.join(path);
    std::fs::write(&file, &text).unwrap();
    super::commit_all(&fixture.root, "Route before changes");
    let changed = text
        .replace("station 50\n", "first stop\n")
        .replace("station 185\n", "second stop\n");
    std::fs::write(&file, &changed).unwrap();
    super::run_git(&fixture.root, &["add", path]);
    std::fs::write(&file, changed.replace("station 110\n", "only on disk\n")).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::Staged, cx);
        app.open_changes(&fixture.checkout, Some(path.into()), cx);
    });
    let key = (fixture.checkout.clone(), path.to_owned());
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    assert!(draw_until(&fixture, cx, "diff-expand-context"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        let patch = &app.files_panel.git_diff[&key];
        assert_eq!(patch.hunks.len(), 2);
        assert!(!patch.patch.contains("station 110"));
        let state = app.diff_pane.diff_view.as_ref().unwrap().state.clone();
        let first = window.find(("review-new", 50usize)).bounds().top();
        assert_eq!(state.read(cx).expansion_lines(), 20);
        assert_eq!(state.read(cx).context_lines(), Some(3));
        assert!(window.find(("expand-up", 0usize)).visible());
        assert!(window.find(("expand-down", 53usize)).visible());
        assert!(window.find(("expand-up", 53usize)).visible());
        window.click(("expand-down", 53usize), cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(window.find(("review-new", 50usize)).bounds().top(), first);
        // The newly disclosed rows push the next control below a short viewport.
        window.scroll(
            "review-patch",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-305.))),
            cx,
        );
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.find(("expand-down", 73usize)).visible());
        window.click(("expand-up", 73usize), cx);
        window.render_frame(cx);
        assert!(window.find(("expand", 73usize)).visible());
        window.click(("expand", 73usize), cx);
        window.render_frame(cx);
        assert!(window.try_find(("expand", 73usize)).is_none());
        window.click("diff-collapse-context", cx);
        window.press("home", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.find(("expand", 53usize)).visible());
        window.click("diff-expand-context", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find(("expand", 53usize)).is_none());
        assert_eq!(window.find("diff-expand-context").disabled(), Some(true));
        assert!(window.find("diff-open-source-road.txt").visible());
        state.update(cx, |state, cx| {
            state.scroll_to_line(
                gpui_kit::component::diff::DiffLinePosition::new(path, DiffSide::Modified, 110),
                cx,
            )
        });
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            state
                .read(cx)
                .top_visible_line(DiffSide::Modified)
                .unwrap()
                .line()
                >= 100
        );
        let selected = DiffLineRange::new(path, DiffSide::Modified, 110, 110);
        state.update(cx, |state, cx| {
            state.set_selected_lines(Some(selected.clone()), cx)
        });
        assert_eq!(state.read(cx).selected_text(cx).trim(), "station 110");
        assert!(window.try_find(("review-new", 110usize)).is_none());
        window.click("diff-collapse-context", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(state.read(cx).context_lines(), Some(3));
        assert!(!window
            .find("diff-expand-context")
            .disabled()
            .unwrap_or(false));
        assert_eq!(state.read(cx).selected_lines(), Some(selected));
        window.press("home", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        window.click(("review-new", 50usize), cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.line_start, 50);
        assert_eq!(draft.code, "first stop");
    })
    .unwrap();
    close(&fixture, cx);
}

/// The staged change set is the index against the last commit, and the pane says so.
#[gpui_kit::test]
async fn the_staged_origin_names_the_index_against_the_last_commit(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("staged.txt"), "staged\n").unwrap();
    let output = std::process::Command::new("git")
        .current_dir(&fixture.root)
        .args(["add", "staged.txt"])
        .output()
        .unwrap();
    assert!(output.status.success());
    // The file was edited again after it was staged: the index still holds what was
    // staged, and the file on disk holds something else.
    std::fs::write(fixture.root.join("staged.txt"), "staged\nmore\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::Staged, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_comparison_label(&fixture.checkout),
            "All changes · Staged"
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("origin-crumb").label(), Some("Staged"));
    })
    .unwrap();
    // The pane shows the change the index holds, and not the edit that came after it.
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("staged.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "staged.txt".into()))
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        let diff = app
            .files_panel
            .git_diff
            .get(&(fixture.checkout.clone(), "staged.txt".to_owned()))
            .unwrap();
        assert!(diff.patch.contains("+staged"), "{}", diff.patch);
        assert!(!diff.patch.contains("+more"), "{}", diff.patch);
    });
    close(&fixture, cx);
}

/// A review names the change set it is about: the files on disk are one thing and the
/// index another, and a file that named a branch range about either would be naming
/// another change set.
#[gpui_kit::test]
async fn a_review_names_the_change_set_it_is_about(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "review\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    let checkout = fixture.view.read_with(cx, |app, _| {
        app.navigation.checkout(&fixture.checkout).cloned().unwrap()
    });
    fixture.view.read_with(cx, |app, _| {
        let origin = app.effective_origin(&fixture.checkout);
        assert_eq!(app.review_range(&checkout, &origin), "main..main");
    });
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::WorkingTree, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        let origin = app.effective_origin(&fixture.checkout);
        assert_eq!(app.review_range(&checkout, &origin), "on disk");
    });
    fixture.view.update(cx, |app, cx| {
        app.set_diff_origin(DiffOrigin::Staged, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    fixture.view.read_with(cx, |app, _| {
        let origin = app.effective_origin(&fixture.checkout);
        assert_eq!(app.review_range(&checkout, &origin), "staged");
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn clearing_review_exports_requires_confirmation(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "review\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;

    fixture.view.update(cx, |app, cx| {
        app.navigation.review_storage = muster_core::review::ReviewStorage::Default;
        app.open_review_clear_confirmation(cx);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("confirm-clear-review-exports").is_some());
        window.click("cancel-clear-review-exports", cx);
        window.render_frame(cx);
        assert!(window.try_find("confirm-clear-review-exports").is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn tree_selection_waits_for_a_successful_read_and_preserves_other_drafts(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), b"binary\0").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_directory(repo, checkout, String::new(), window, cx);
            app.open_terminal_link(
                &fixture.checkout,
                crate::terminal::LinkTarget::Path("first.txt".into()),
                None,
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, cx| {
        window.try_find("file-control:second.txt").is_some()
            && fixture.view.read(cx).document_pane.document_view.is_some()
    })
    .await;
    let first = "file-control:first.txt";
    let second = "file-control:second.txt";
    cx.update_window(fixture.handle, |_, window, cx| {
        assert_eq!(window.find(first).selected(), Some(true));
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        window.click(second, cx);
        assert_eq!(
            fixture.view.read(cx).files_panel.selected_file[&fixture.checkout],
            "first.txt"
        );
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "retry-read-second.txt"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("select-item-first.txt (edited)", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "original draft");
        let app = fixture.view.read(cx);
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
        assert_eq!(window.find(first).selected(), Some(true));
        assert_eq!(window.find(second).selected(), Some(false));
        window.click("close-document", cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Save", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .document_target
            .is_none()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(second, cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "retry-read-second.txt"));
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original draft"
    );
    std::fs::write(fixture.root.join("second.txt"), "readable").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert_eq!(window.find(first).selected(), Some(true));
        assert_eq!(window.find(second).selected(), Some(false));
        window.click("retry-read-second.txt", cx);
        assert_eq!(window.find(first).selected(), Some(true));
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.text() == Some("readable"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(first).selected(), Some(false));
        assert_eq!(window.find(second).selected(), Some(true));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_superseded_read_cannot_change_the_tree_selection(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "superseded").unwrap();
    open(cx, &fixture, "first.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_document(repo, checkout, "second.txt".into(), window, cx);
            assert_eq!(
                app.files_panel.selected_file[&fixture.checkout],
                "first.txt"
            );
            // Invalidate the request before its successful read can publish.
            app.clear_document(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.open_document.is_none());
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout],
            "first.txt"
        );
    });
    close(&fixture, cx);
}

/// Retry answers the failure it is showing.
///
/// A directory that could not be listed and a file that could not be read are
/// two different operations on one path, and a retry that repeats the wrong one
/// fails the same way forever: listing a file answers `ENOTDIR` every time.
#[gpui_kit::test]
async fn retry_after_a_failed_read_reads_the_file_again(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "late.txt".to_owned();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, path.clone(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .document_errors
            .contains_key(&(fixture.checkout.clone(), "late.txt".into()))
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.files_panel
                .file_errors
                .contains_key(&(fixture.checkout.clone(), "late.txt".into())),
            "a failed read was filed as a failed listing"
        );
        assert!(app.document_pane.open_document.is_none());
        assert_eq!(
            app.document_pane
                .document_target
                .as_ref()
                .map(|(_, path)| path.as_str()),
            Some("late.txt")
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("document-loading").is_none());
        assert!(window.try_find("retry-read-late.txt").is_some());
        assert!(window.try_find("item-crumb").is_some());
    })
    .unwrap();
    std::fs::write(fixture.root.join(&path), "here now\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("retry-read-{path}"), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.text() == Some("here now\n"))
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.document_errors.is_empty(),
            "the failure outlived its retry"
        );
        assert!(app
            .files_panel
            .file_errors
            .values()
            .all(|error| !error.contains("late.txt")));
    });
    close(&fixture, cx);
}

/// A refresh reads an expanded change's diff only where that diff is drawn.
#[gpui_kit::test]
async fn a_refresh_reads_expanded_diffs_only_while_the_change_set_is_open(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\n").unwrap();
    let key = (fixture.checkout.clone(), "change.txt".to_owned());
    fixture.view.update(cx, |app, cx| {
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.diff_pane.expanded_diffs.insert(key.clone());
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .contains_key(&fixture.checkout)
    })
    .await;
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.files_panel.git_diff_request.is_empty()
                && app.files_panel.diff_queue.waiting() == 0,
            "a refresh read diffs that nothing was drawing"
        );
    });
    fixture.view.update(cx, |app, cx| {
        app.diff_pane.open_diff = Some((fixture.checkout.clone(), None));
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        let app = fixture.view.read(cx);
        !app.files_panel
            .git_status_running
            .contains(&fixture.checkout)
            && app
                .files_panel
                .git_diff
                .get(&key)
                .is_some_and(|diff| diff.path == "change.txt")
    })
    .await;
    close(&fixture, cx);
}

/// A burst of expansions is answered: every one of them ends in a diff or in a
/// reported failure, and none of them is left waiting on a read that is not
/// coming.
#[gpui_kit::test]
async fn a_burst_of_expansions_answers_every_one_of_them(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // Twice the four reads this window allows to exist at once, so the queue
    // has to hand out the rest as slots free.
    let count = 8;
    for index in 0..count {
        std::fs::write(fixture.root.join(format!("c{index}.txt")), "one\n").unwrap();
    }
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|status| status.files.len() >= count)
    })
    .await;
    let paths: Vec<String> = fixture.view.read_with(cx, |app, _| {
        app.files_panel.git_status[&fixture.checkout]
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect()
    });
    fixture.view.update(cx, |app, cx| {
        for path in &paths {
            app.diff_pane
                .expanded_diffs
                .insert((fixture.checkout.clone(), path.clone()));
            app.request_file_diff(&fixture.checkout, path, cx);
        }
    });
    let expected = paths.len();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        let app = fixture.view.read(cx);
        app.files_panel.diff_queue.running() == 0
            && app.files_panel.diff_queue.waiting() == 0
            && app.files_panel.git_diff_request.is_empty()
            && paths
                .iter()
                .filter(|path| {
                    app.files_panel
                        .git_diff
                        .contains_key(&(fixture.checkout.clone(), (*path).clone()))
                        || app
                            .files_panel
                            .git_diff_errors
                            .contains_key(&(fixture.checkout.clone(), (*path).clone()))
                })
                .count()
                == expected
    })
    .await;
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn large_json_uses_one_retained_unified_view_with_real_source_coordinates(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::diff::{DiffLineRange, DiffMode, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("package.json"), "{}\n").unwrap();
    super::run_git(&fixture.root, &["add", "package.json"]);
    super::run_git(
        &fixture.root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "json",
        ],
    );
    let body = format!(
        "{{\n{}  \"last\": true\n}}\n",
        (0..1500)
            .map(|i| format!("  \"key{i}\": {i},\n"))
            .collect::<String>()
    );
    std::fs::write(fixture.root.join("package.json"), &body).unwrap();
    let key = (fixture.checkout.clone(), "package.json".to_owned());
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("package.json".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let first = fixture.view.read_with(cx, |app, cx| {
        let diff = &app.files_panel.git_diff[&key];
        assert!(diff.large && !diff.too_large && diff.patch.contains("key1499"));
        let state = app.diff_pane.diff_view.as_ref().unwrap().state.clone();
        assert_eq!(state.read(cx).mode(), DiffMode::Unified);
        assert_eq!(state.read(cx).files()[0].language().as_ref(), "json");
        state
    });
    first.update(cx, |state, cx| {
        state.set_selected_lines(
            Some(DiffLineRange::new("package.json", DiffSide::Modified, 2, 3)),
            cx,
        );
        let selected = state.selected_text(cx);
        assert!(
            selected.contains("\"key0\"") && selected.contains("\"key1\""),
            "{selected}"
        );
        assert!(!selected.contains("@@") && !selected.starts_with('+'));
        state.set_selected_lines(
            Some(DiffLineRange::new("package.json", DiffSide::Original, 1, 1)),
            cx,
        );
        assert_eq!(state.selected_text(cx).trim(), "{}");
    });
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.diff_view.as_ref().unwrap().state.entity_id(),
            first.entity_id()
        )
    });

    // All files share one native virtual list, not a nested viewport per file.
    std::fs::write(fixture.root.join("other.json"), "{\"ready\": true}\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, None, cx);
        app.request_git_status(&fixture.checkout, cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_status
            .get(&fixture.checkout)
            .is_some_and(|s| s.files.len() == 2)
    })
    .await;
    fixture.view.update(cx, |app, cx| {
        for path in ["package.json", "other.json"] {
            app.diff_pane
                .expanded_diffs
                .insert((fixture.checkout.clone(), path.into()));
            app.request_file_diff(&fixture.checkout, path, cx);
        }
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        let app = fixture.view.read(cx);
        app.files_panel.git_diff.contains_key(&key)
            && app
                .files_panel
                .git_diff
                .contains_key(&(fixture.checkout.clone(), "other.json".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let all = fixture.view.read_with(cx, |app, cx| {
        let state = app.diff_pane.diff_view.as_ref().unwrap().state.clone();
        assert_eq!(state.read(cx).files().len(), 2);
        assert!(!state.read(cx).is_file_collapsed("package.json"));
        state
    });
    assert_ne!(all.entity_id(), first.entity_id());
    let package_file = |cx: &App| {
        all.read(cx)
            .files()
            .iter()
            .find(|file| file.path().as_str() == "package.json")
            .unwrap()
            .clone()
    };
    let original = cx.update(|cx| package_file(cx));

    // Same-length content changes still replace parsed data, not the viewer entity.
    std::fs::write(fixture.root.join("other.json"), "{\"ready\": null}\n").unwrap();
    fixture
        .view
        .update(cx, |app, cx| app.request_git_status(&fixture.checkout, cx));
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .get(&(fixture.checkout.clone(), "other.json".into()))
            // An untracked file already has "null" in the /dev/null header.
            .is_some_and(|d| d.patch.contains(r#"+{"ready": null}"#))
    })
    .await;
    // A new listing can move an unchanged file to a different slot.
    fixture.view.update(cx, |app, cx| {
        app.files_panel
            .git_status
            .get_mut(&fixture.checkout)
            .unwrap()
            .files
            .reverse();
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.diff_pane.diff_view.as_ref().unwrap().state.entity_id(),
            all.entity_id()
        )
    });
    cx.update(|cx| {
        let retained = package_file(cx);
        assert!(
            std::ptr::eq(
                original.source_lines().next().unwrap().1,
                retained.source_lines().next().unwrap().1,
            ),
            "unaffected file was reparsed"
        );
        assert!(all
            .read(cx)
            .files()
            .iter()
            .find(|file| file.path().as_str() == "other.json")
            .unwrap()
            .source_lines()
            .any(|(_, text)| text.as_str() == r#"{"ready": null}"#));
    });
    // Parser refusals survive subsequent frames rather than becoming a clean diff.
    fixture.view.update(cx, |app, cx| {
        let diff = app.files_panel.git_diff.get_mut(&key).unwrap();
        diff.patch = "not a unified patch".into();
        diff.revision.push_str("-invalid");
        cx.notify();
    });
    for _ in 0..2 {
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        fixture.view.read_with(cx, |app, _| {
            assert!(app
                .diff_pane
                .diff_view
                .as_ref()
                .unwrap()
                .parse_errors
                .contains_key("package.json"));
        });
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
fn diff_refresh_preserves_only_matching_syntax_and_starts_at_the_viewport(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffSide, DiffState};
    use gpui_kit::component::Theme;

    let fixture = open_git(cx);
    let file = |name: &str| {
        DiffFile::parse(&format!(
            "--- a/{name}.rs\n+++ b/{name}.rs\n@@ -1 +1 @@\n-old_{name}\n+new_{name}\n"
        ))
        .unwrap()
        .remove(0)
        .with_language("rust")
    };
    let (a, b) = (file("a"), file("b"));
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let state = cx.new(|cx| {
        DiffState::new([], cx).with_syntax_highlighter(move |_, text| {
            recorded.lock().unwrap().push(text.to_owned());
            vec![(0..3, gpui_kit::HighlightStyle::default())]
        })
    });
    let position = |path| DiffLinePosition::new(path, DiffSide::Modified, 1);
    state.update(cx, |state, cx| {
        state.set_files([a.clone(), b.clone()], cx);
        state.scroll_to_line(position("b.rs"), cx);
    });
    cx.run_until_parked();
    let initial = std::mem::take(&mut *calls.lock().unwrap());
    assert!(initial[0].contains("old_b"), "{initial:?}");
    state.update(cx, |state, cx| {
        let theme = Theme::global(cx).highlight_theme.clone();
        let both = state.presentation_bytes();
        let changed = b.with_syntax_source(DiffSide::Modified, "new_b\n// context\n");
        state.set_files([changed, a], cx);
        assert!(state.presentation_bytes() < both);
        let ready = |path| {
            state
                .syntax_highlights_for_test(&position(path), theme.as_ref())
                .is_some_and(|styles| !styles.is_empty())
        };
        assert!(ready("a.rs"));
        assert!(!ready("b.rs"));
    });
    cx.run_until_parked();
    let refreshed = calls.lock().unwrap();
    assert_eq!(refreshed.len(), 2);
    assert!(refreshed.iter().all(|text| text.contains("_b")));
    drop(refreshed);
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn diff_full_source_spans_keep_crlf_tabs_and_unicode_coordinates(cx: &mut TestAppContext) {
    use gpui_kit::base::input::HighlightStyleResolver;
    use gpui_kit::component::diff::{
        DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState,
    };
    use gpui_kit::component::Theme;
    let fixture = open_git(cx);
    let file = DiffFile::parse("--- a/a.rs\n+++ b/a.rs\n@@ -5 +5 @@\n-\told 🦀\r\n+\tnew 🦀\r\n")
        .unwrap()
        .remove(0)
        .with_syntax_source(
            DiffSide::Original,
            "fn main() {\r\n/*\r\none\r\ntwo\r\n\told 🦀\r\n*/\r\n}\r\n",
        )
        .with_syntax_source(
            DiffSide::Modified,
            "fn main() {\r\n/*\r\none\r\ntwo\r\n\tnew 🦀\r\n*/\r\n}\r\n",
        );
    let state = cx.new(|cx| DiffState::new([], cx));
    for (file, limit, coloured) in [
        (file.clone(), 1000, [true, true]),
        (
            file.clone()
                .with_syntax_source(DiffSide::Modified, "wrong\n"),
            1000,
            [true, false],
        ),
        (file, 5, [false, false]),
    ] {
        state.update(cx, |state, cx| {
            state.set_syntax_max_line_length(limit, cx);
            state.set_files([file], cx);
        });
        let position = DiffLinePosition::new("a.rs", DiffSide::Original, 5);
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            state
                .read(cx)
                .syntax_highlights_for_test(&position, Theme::global(cx).highlight_theme.as_ref())
                .is_some()
        })
        .await;
        cx.update(|cx| {
            let theme = Theme::global(cx).highlight_theme.clone();
            for (side, text) in [
                (DiffSide::Original, "\told 🦀\r\n"),
                (DiffSide::Modified, "\tnew 🦀\r\n"),
            ] {
                let position = DiffLinePosition::new("a.rs", side, 5);
                let styles = state
                    .read(cx)
                    .syntax_highlights_for_test(&position, theme.as_ref())
                    .unwrap();
                if coloured[side as usize] {
                    assert_eq!(styles.len(), 1);
                    assert_eq!(
                        styles[0].0,
                        0..12,
                        "capture maps through the expanded tab, not its source byte"
                    );
                    assert_eq!(styles[0].1.color, theme.style("comment").unwrap().color);
                } else {
                    assert!(styles.is_empty());
                }
                let file = &state.read(cx).files()[0];
                assert_eq!((file.additions(), file.deletions()), (1, 1));
                state.update(cx, |state, cx| {
                    state.set_selected_lines(Some(DiffLineRange::new("a.rs", side, 5, 5)), cx);
                    assert_eq!(state.selected_text(cx), text);
                });
            }
        });
    }
    close(&fixture, cx);
}

/// The opening tags are outside every hunk. Both changed and context rows
/// must use the complete old/new parse, not injected parses of hunk fragments.
#[gpui_kit::test]
async fn diff_injections_use_full_sources_without_moving_review_anchors(cx: &mut TestAppContext) {
    use gpui_kit::base::input::HighlightStyleResolver;
    use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
    use gpui_kit::component::highlighter::SyntaxHighlighter;
    use gpui_kit::component::{Rope, Theme};

    let fixture = open_git(cx);
    let script = format!(
        "{}import {{ value }} from \"before\";\nconst label = \"before\";\n// context comment\n{}",
        "// padding\n".repeat(8),
        "// padding\n".repeat(8),
    );
    let vue = format!(
        "<template>\n{}  <p class=\"before\">Label</p>\n{}</template>\n<script setup lang=\"ts\">\n{script}</script>\n<style scoped>\n.card {{\n{}  color: red;\n{}}}\n</style>\n",
        "  <div>context</div>\n".repeat(8), "  <div>context</div>\n".repeat(8),
        "  padding: 0;\n".repeat(8), "  padding: 0;\n".repeat(8),
    );
    let markdown = format!("# Embedded code\n\n```javascript\n{script}```\n");
    for (path, old) in [("component.vue", vue), ("embedded.md", markdown)] {
        std::fs::write(fixture.root.join(path), &old).unwrap();
        commit_all(&fixture.root, "embedded syntax baseline");
        // The inserted line shifts the new-side CSS coordinates independently.
        let new = old
            .replace("before", "after")
            .replace("color: red", "color: blue")
            .replace("const label", "const extra = 1;\nconst label");
        std::fs::write(fixture.root.join(path), &new).unwrap();
        let key = (fixture.checkout.clone(), path.to_owned());
        fixture.view.update(cx, |app, cx| {
            app.open_changes(&fixture.checkout, Some(path.into()), cx);
        });
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            fixture
                .view
                .read(cx)
                .files_panel
                .git_diff
                .contains_key(&key)
        })
        .await;
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        let state = fixture.view.read_with(cx, |app, _| {
            let diff = &app.files_panel.git_diff[&key];
            assert!(
                !diff.patch.contains("<script"),
                "the hunk must not know its host block"
            );
            assert!(!diff.patch.contains("<style"));
            assert!(
                !diff.patch.contains("```"),
                "the fence must be outside the hunk"
            );
            assert_eq!(diff.syntax_sources.as_ref().unwrap()[0].as_ref(), old);
            assert_eq!(diff.syntax_sources.as_ref().unwrap()[1].as_ref(), new);
            app.diff_pane.diff_view.as_ref().unwrap().state.clone()
        });
        let position = DiffLinePosition::new(
            path,
            DiffSide::Modified,
            new.lines()
                .position(|line| line.starts_with("import"))
                .unwrap()
                + 1,
        );
        cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
            state
                .read(cx)
                .syntax_highlights_for_test(&position, Theme::global(cx).highlight_theme.as_ref())
                .is_some()
        })
        .await;
        cx.update(|cx| {
            let theme = Theme::global(cx).highlight_theme.clone();
            let theme = theme.as_ref();
            for (side, source, string) in [
                (DiffSide::Original, old.as_str(), "\"before\""),
                (DiffSide::Modified, new.as_str(), "\"after\""),
            ] {
                let mut document = SyntaxHighlighter::new(crate::document::syntax_language(path));
                document.update(None, &Rope::from_str(source), None);
                let document_styles = document.styles(&(0..source.len()), theme);
                let mut probes = vec![
                    ("import", 0, "keyword"),
                    ("const label", 0, "keyword"),
                    (string, 1, "string"),
                    ("// context comment", 3, "comment"),
                ];
                if path.ends_with("vue") {
                    probes.extend([
                        ("<p class", 1, "tag"),
                        ("class=", 1, "function"),
                        ("color:", 1, "property"),
                    ]);
                }
                for (needle, inside, token) in probes {
                    let byte = if token == "string" {
                        source.rfind(needle)
                    } else {
                        source.find(needle)
                    }
                    .unwrap()
                        + inside;
                    let line = source[..byte].bytes().filter(|byte| *byte == b'\n').count() + 1;
                    let column = source[..byte]
                        .rfind('\n')
                        .map_or(byte, |start| byte - start - 1);
                    let position = DiffLinePosition::new(path, side, line);
                    let styles = state
                        .read(cx)
                        .syntax_highlights_for_test(&position, theme)
                        .unwrap();
                    let actual = styles
                        .iter()
                        .rev()
                        .find(|(range, _)| range.contains(&column))
                        .and_then(|(_, style)| style.color);
                    let expected = document_styles
                        .iter()
                        .rev()
                        .find(|(range, _)| range.contains(&byte))
                        .and_then(|(_, style)| style.color);
                    assert_eq!(
                        actual, expected,
                        "{path} {side:?} {needle}: diff and document disagree"
                    );
                    assert_eq!(
                        actual,
                        theme.style(token).and_then(|style| style.color),
                        "{path} {side:?} {needle} lacks {token}"
                    );
                    assert!(actual.is_some());
                    state.update(cx, |state, cx| {
                        state.set_selected_lines(
                            Some(gpui_kit::component::diff::DiffLineRange::new(
                                path, side, line, line,
                            )),
                            cx,
                        );
                        assert_eq!(
                            state.selected_text(cx),
                            source.lines().nth(line - 1).unwrap().to_owned() + "\n"
                        );
                    });
                }
            }
        });
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_json_file_is_visible_in_the_actual_workspace_editor(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source = "{\n  \"project\": \"Muster\",\n  \"enabled\": true\n}\n";
    std::fs::write(fixture.root.join("package.json"), source).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "package.json".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let state = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        let input = ("input", state.entity_id());
        let editor = window.find(input);
        assert_eq!(editor.value(), Some(source));
        assert!(
            editor.bounds().size.height.as_f32() > 200.,
            "editor is actually visible"
        );
        assert!(editor.bounds().size.width.as_f32() > 100.);
        window.click("close-document", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.open_document.is_none());
        assert!(app.document_pane.document_target.is_none());
    });
    close(&fixture, cx);
}

/// The open document draws its caret.
///
/// The toolkit's editor draws its caret only once it has been told it is
/// focused, and that answer comes with a frame's report of what holds the
/// keyboard. An editor built and focused in the same frame never hears about
/// it, and a document with no caret in it reads as a picture of a file rather
/// than as something a person can type in.
#[gpui_kit::test]
async fn the_open_document_draws_its_caret(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("main.rs"), "fn main() {}\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "main.rs".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    // The caret wears the toolkit's own caret colour, and it is a narrow bar:
    // nothing else in this window is painted in that colour.
    let caret = cx.read(|cx| gpui_kit::component::Theme::global(cx).caret);
    let mut drawn = false;
    for _ in 0..8 {
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        drawn = cx
            .update_window(fixture.handle, |_, window, _| {
                window.painted_quads().iter().any(|quad| {
                    let Some(color) = quad.background.as_solid() else {
                        return false;
                    };
                    color.h == caret.h
                        && color.s == caret.s
                        && color.l == caret.l
                        && color.a == caret.a
                        && quad.bounds.size.height > quad.bounds.size.width
                })
            })
            .unwrap();
        if drawn {
            break;
        }
    }
    assert!(drawn, "the open document draws its caret");
    close(&fixture, cx);
}

/// The menu is one search field over one list, and `Auto` is its first row.
///
/// The search is drawn above the rows because it is the first thing a person
/// looks for, and `Auto` is a row rather than a heading because it is one of
/// the choices: a menu that pins two rows above its own search asks to be read
/// as two menus. The measurement is geometry, never a glyph advance: a row's
/// text is rounded to whole pixels while its shaped advance is not.
#[gpui_kit::test]
async fn the_grammar_menu_is_a_search_over_one_list(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "notes-without-an-extension";
    std::fs::write(fixture.root.join(path), "name: muster\ncount: 42\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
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
            .is_some_and(|(_, preview)| preview.path() == path)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let search = window.find("document-grammar-search");
        let auto = window.find("document-grammar-auto");
        let plain = window.find("document-grammar-plaintext");
        assert_eq!(
            window.find("document-grammar-auto").label(),
            Some("Auto · no highlighting, selected"),
            "the first row is Auto and it is what this file wears"
        );
        assert_eq!(
            window.find("document-grammar-plaintext").label(),
            Some("Plain text"),
            "Plain text is the second row, not a row of its own above the search"
        );
        assert_eq!(
            (auto.bounds().size.height, plain.bounds().size.height),
            (px(28.), px(28.)),
            "every row is the height Legacy's menu row is"
        );
        assert_eq!(
            auto.bounds().origin.x,
            plain.bounds().origin.x,
            "rows share one column"
        );
        assert_eq!(
            window.find("document-grammar-plaintext").selected(),
            Some(false),
            "Plain text is not the choice this file wears"
        );
        // The search sits above the rows: its own field, not a row of the list.
        assert!(
            search.bounds().bottom() <= auto.bounds().origin.y,
            "the search is above the list it filters"
        );

        // Walk to both ends through real key events. The Zig option is the last
        // grammar, and its rectangle must stay inside the clipped list after the
        // downward scroll; Auto is visible again after traversing back up.
        window.click("document-grammar-search", cx);
        for _ in 0..100 {
            window.press("down", cx);
        }
        window.render_frame(cx);
        let list = window.find("document-grammar-list").bounds();
        let last_row = window.find("document-grammar-zig");
        assert_eq!(last_row.selected(), Some(true));
        assert!(last_row.bounds().origin.y >= list.origin.y);
        assert!(last_row.bounds().bottom() <= list.bottom());
        for _ in 0..100 {
            window.press("up", cx);
        }
        window.render_frame(cx);
        let first_row = window.find("document-grammar-auto");
        assert_eq!(first_row.selected(), Some(true));
        assert!(first_row.bounds().origin.y >= list.origin.y);
        assert!(first_row.bounds().bottom() <= list.bottom());
    })
    .unwrap();

    // The keyboard walks the list, and the row it lands on is the one it wears.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar-search", cx);
        window.input("yaml", cx);
        assert_eq!(
            window.find("document-grammar-yaml").selected(),
            Some(true),
            "the filtered keyboard target is visibly selected"
        );
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.document_pane
                .document_language_overrides
                .values()
                .next()
                .map(String::as_str),
            Some("yaml"),
            "the filtered keyboard target is the language that Enter confirms"
        );
    });
    close(&fixture, cx);
}

/// The menu opens on the row the keyboard points at.
///
/// The list and the highlight are one thing: a list left scrolled away from
/// the row the keyboard points at hides that row, and a menu that opens on
/// the bottom of its list points at a row nobody can see.
#[gpui_kit::test]
async fn the_grammar_menu_opens_on_the_row_the_keyboard_points_at(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "notes-without-an-extension";
    std::fs::write(fixture.root.join(path), "name: muster\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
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
            .is_some_and(|(_, preview)| preview.path() == path)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // Walk the keyboard past the first screen, so the list is scrolled away
    // from the row the keyboard started on.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar-search", cx);
        for _ in 0..20 {
            window.press("down", cx);
        }
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.document_pane.document_grammar_open,
            "the menu is closed"
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let list = window.find("document-grammar-list").bounds();
        let first = window.find("document-grammar-auto");
        assert_eq!(
            first.selected(),
            Some(true),
            "the reopened menu points at its first row"
        );
        assert!(
            first.bounds().origin.y >= list.origin.y && first.bounds().bottom() <= list.bottom(),
            "the reopened menu shows the row it points at"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The search puts the list back at the row the keyboard points at.
///
/// A typed character re-filters the list, so the row the keyboard was on is
/// no longer a row: the keyboard goes back to the first of what is left, and
/// the list goes with it rather than staying where the old list was.
#[gpui_kit::test]
async fn the_grammar_menu_search_puts_the_list_back_at_the_first_row(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "notes-without-an-extension";
    std::fs::write(fixture.root.join(path), "name: muster\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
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
            .is_some_and(|(_, preview)| preview.path() == path)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-grammar-search", cx);
        for _ in 0..20 {
            window.press("down", cx);
        }
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| window.input("t", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let list = window.find("document-grammar-list").bounds();
        let first = window.find("document-grammar-auto").bounds();
        let last = window.find("document-grammar-typescript").bounds();
        // The search left more rows than the list shows, so the list can be
        // scrolled away from its first row.
        assert!(
            last.bottom() - first.top() > list.size.height,
            "the search left a list taller than the viewport"
        );
        assert_eq!(
            window.find("document-grammar-auto").selected(),
            Some(true),
            "the search puts the keyboard back at the first row"
        );
        assert!(
            first.origin.y >= list.origin.y && first.bottom() <= list.bottom(),
            "the list shows the row the keyboard points at"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_reader_can_force_the_grammar_a_file_wears(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "notes-without-an-extension";
    let source = "name: muster\ncount: 42\nenabled: true\n";
    std::fs::write(fixture.root.join(path), source).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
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
            .is_some_and(|(_, preview)| preview.path() == path)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("document-grammar").label(),
            Some("Choose syntax highlighting language, currently Auto (no highlighting)")
        );
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.input("yaml", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let state = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone()
    });
    assert_eq!(
        state.read_with(cx, |state, _| state.language_name().to_string()),
        "yaml"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            state.read(cx).focus_handle(cx).is_focused(window),
            "choosing a grammar returns focus to the editor"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.document_pane
                .document_language_overrides
                .values()
                .next()
                .map(String::as_str),
            Some("yaml")
        );
        assert!(
            !app.document_pane.document_grammar_open,
            "choosing a grammar closes its menu"
        );
    });
    let (yaml_colors, plain_colors) = cx.update(|cx| {
        let text = state.read(cx).text().clone();
        let theme = gpui_kit::component::Theme::global(cx);
        let colors = |language: &str| {
            let mut highlighter =
                gpui_kit::component::highlighter::SyntaxHighlighter::new(language);
            highlighter.update(None, &text, None);
            highlighter
                .styles(&(0..source.len()), theme.highlight_theme.as_ref())
                .iter()
                .filter_map(|(_, style)| style.color)
                .collect::<Vec<_>>()
        };
        (colors("yaml"), colors("plaintext"))
    });
    assert!(yaml_colors
        .iter()
        .any(|color| Some(color) != yaml_colors.first()));
    assert_ne!(
        yaml_colors, plain_colors,
        "forcing YAML changes token colours"
    );

    // A choice follows the file through another document instead of staying on the pane.
    let other_path = "other.txt";
    std::fs::write(fixture.root.join(other_path), "plain\n").unwrap();
    for selected_path in [other_path, path] {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                app.request_document(repo, checkout, selected_path.into(), window, cx);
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
                .is_some_and(|(_, preview)| preview.path() == selected_path)
        })
        .await;
    }
    let restored = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone()
    });
    assert_eq!(
        restored.read_with(cx, |state, _| state.language_name().to_string()),
        "yaml",
        "the file keeps its forced grammar when reopened"
    );

    // The search filters the whole list, Plain text among it: a row nobody can
    // reach is a row that does not exist, so it is typed for.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.input("plain", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("document-grammar-plaintext").label(),
            Some("Plain text"),
            "the search leaves the row it names"
        );
        window.click("document-grammar-plaintext", cx);
    })
    .unwrap();
    let plain_text = fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.document_pane
                .document_language_overrides
                .values()
                .next()
                .map(String::as_str),
            Some("plaintext")
        );
        app.document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone()
    });
    assert_eq!(
        plain_text.read_with(cx, |state, _| state.language_name().to_string()),
        "plaintext"
    );

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-grammar", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-grammar-auto", cx);
    })
    .unwrap();
    let restored = fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.document_language_overrides.is_empty());
        app.document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone()
    });
    assert_eq!(
        restored.read_with(cx, |state, _| state.language_name().to_string()),
        "plaintext",
        "Auto restores the extension's choice"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_refresh_during_a_status_read_is_coalesced_not_lost(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let before = fixture.view.update(cx, |app, cx| {
        app.request_git_status(&fixture.checkout, cx);
        let before = app.files_panel.git_status_request[&fixture.checkout];
        app.request_git_status(&fixture.checkout, cx);
        app.request_git_status(&fixture.checkout, cx);
        assert_eq!(
            app.files_panel.git_status_request[&fixture.checkout],
            before.wrapping_add(2)
        );
        assert!(app
            .files_panel
            .git_status_running
            .contains(&fixture.checkout));
        before
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        let app = fixture.view.read(cx);
        !app.files_panel
            .git_status_running
            .contains(&fixture.checkout)
            && app.files_panel.git_status.contains_key(&fixture.checkout)
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.files_panel.git_status_request[&fixture.checkout],
            before.wrapping_add(3),
            "two pending refreshes launch one fresh snapshot after the old read"
        );
    });
    close(&fixture, cx);
}

/// The two lists stand on Legacy's columns.
///
/// Every distance here is a difference between two drawn bounds, so the check
/// is about where a column starts and not about how wide a glyph is: the file
/// tree's fold slot at the panel's own 8px and one 14px step per level, a
/// change row one step in from the heading above it, and every row exactly as
/// tall as the next.
#[gpui_kit::test]
async fn the_file_and_change_lists_line_up_on_legacy_columns(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("src")).unwrap();
    std::fs::write(fixture.root.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(fixture.root.join("top.txt"), "tracked\n").unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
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
        "add files",
    ]);
    std::fs::write(fixture.root.join("top.txt"), "changed\n").unwrap();

    fixture.view.update(cx, |app, cx| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
        app.files_panel.inspector_tab = InspectorTab::Files;
        cx.notify();
    });
    // The window opened before these files existed, so its first listing is
    // already the empty one; ask again the way a reader opening a folder does.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .file_entries
                .remove(&(fixture.checkout.clone(), String::new()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), String::new()))
            .is_some_and(|entries| !entries.is_empty())
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        // The control is laid over its row, so its bounds are the row's box:
        // every distance below is measured from the row's own left edge.
        let row = window.find("file-control:src").bounds();
        let slot = window.find("file-slot-src").bounds();
        assert_eq!(row.size.height, px(26.), "a row is one row tall");
        assert_eq!(
            slot.origin.x - row.origin.x,
            px(8.),
            "the fold slot starts at the panel's own gutter"
        );
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .expanded_files
                .insert((fixture.checkout.clone(), "src".into()));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, "src".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&(fixture.checkout.clone(), "src".into()))
            .is_some_and(|entries| !entries.is_empty())
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let row = window.find("file-control:src/main.rs").bounds();
        let slot = window.find("file-slot-src/main.rs").bounds();
        assert_eq!(
            slot.origin.x - row.origin.x,
            px(22.),
            "a level in is one 14px step"
        );
    })
    .unwrap();

    fixture.view.update(cx, |app, cx| {
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.request_git_status(&fixture.checkout, cx);
        cx.notify();
    });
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
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let group = window.find("change-group-/").bounds();
        let row = window.find("change-control-top.txt").bounds();
        let icon = window.find("change-icon-top.txt").bounds();
        let status = window.find("row-top.txt-status").bounds();
        assert_eq!(icon.size.width, px(14.));
        assert!(icon.left() >= row.left() && icon.right() < status.left());
        let name = window.find("change-name-top.txt").bounds();
        let addition = window.find("row-top.txt-add").bounds();
        assert_eq!(row.size.height, px(26.), "a row is one row tall");
        assert_eq!(
            group.origin.x - row.origin.x,
            px(0.),
            "the heading sits on the panel's own edge"
        );
        assert_eq!(
            status.origin.x - row.origin.x,
            px(22.),
            "status starts one step in from the heading above it"
        );
        assert!(status.right() <= name.origin.x, "status precedes the name");
        assert!(name.right() <= addition.origin.x, "counts follow the name");
    })
    .unwrap();
    for status in ["R", "C", "T", "??"] {
        fixture.view.update(cx, |app, cx| {
            app.files_panel
                .git_status
                .get_mut(&fixture.checkout)
                .unwrap()
                .files[0]
                .status = status.into();
            app.diff_pane.open_diff = Some((fixture.checkout.clone(), None));
            cx.notify();
        });
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            // The chip is still there: a status the file tree's marker filter
            // drops must not leave the change list or the header blank.
            assert!(
                window.find("row-top.txt-status").visible(),
                "{status} keeps its chip in the change list"
            );
            assert!(
                window.find("diff-status-top.txt").visible(),
                "{status} keeps its letter in the diff header"
            );
        })
        .unwrap();
    }
    close(&fixture, cx);
}

/// A Markdown document is read as a document, and its source is one click away.
///
/// Legacy rendered a `.md` file rather than showing it as code, with a rendered
/// reading and its source behind a control. The rendered reading is the toolkit's
/// own text view — which is what paints its fences with the `muster-content`
/// tokens this window installed — and both readings are one document's two views,
/// not two reads of the file.
#[gpui_kit::test]
async fn a_markdown_document_opens_rendered_and_reads_as_source_on_request(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let source =
        "---\ntitle: Muster\n---\n\n# Heading\n\n- one\n- two\n\n```rust\nlet x = 1;\n```\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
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
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("document-markdown").is_some(),
            "a Markdown file is read as a document"
        );
        assert!(
            window.try_find("document-grammar").is_none(),
            "rendered Markdown has no source grammar selector"
        );
        assert_eq!(
            window.find("document-reading-mode").label(),
            Some("Markdown")
        );
        assert_eq!(
            window.find("document-toggle-reading").label(),
            Some("Read this document as its source"),
            "and the header offers the reading it is not on"
        );
        // The source is still there, whole, for the other reading.
        let state = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .expect("a view")
            .state
            .clone();
        assert_eq!(state.read(cx).text().to_string(), source);
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, _cx| {
        assert!(
            window.try_find("document-markdown").is_none(),
            "the source reading is the editor"
        );
        assert!(
            window.try_find("document-toggle-reading").is_some(),
            "and the header still offers the other reading"
        );
        assert!(
            window.try_find("document-grammar").is_some(),
            "the source reading offers a grammar selector"
        );
    })
    .unwrap();

    // And back again: the two readings are one document, not a re-read.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("document-markdown").is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

/// A raster file is drawn directly without creating an editable text document.
#[gpui_kit::test]
async fn a_png_file_opens_as_a_direct_image_preview(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.data"), ONE_PIXEL_PNG).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "diagram.data".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.as_ref().is_some_and(|(_, preview)| {
            matches!(preview, crate::document::DocumentPreview::Image { path, .. } if path == "diagram.data")
        })
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("document-picture").is_some());
        assert!(window.try_find("document-toggle-reading").is_none());
        assert!(window.try_find("document-grammar").is_none());
        assert!(window.try_find("format-document").is_none());
        assert!(fixture.view.read(cx).document_pane.document_view.is_none());
        window.click("close-document", cx);
    })
    .unwrap();
    close(&fixture, cx);
}

/// A picture the pane drew is retired with the document that was showing it.
///
/// The application keeps a decoded picture until it is told otherwise, so a
/// document that is closed has to give its picture up: otherwise every
/// document this window ever showed would keep its picture alive for the rest
/// of the application's life.
#[gpui_kit::test]
async fn a_closed_document_gives_up_the_picture_it_was_showing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.data"), ONE_PIXEL_PNG).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "diagram.data").await;

    let picture = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .open_document
            .as_ref()
            .and_then(|(_, preview)| preview.image())
            .cloned()
            .expect("the preview holds the picture the pane draws")
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            picture.is_asset_cached(cx),
            "a picture the pane drew is the application's to keep"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-document", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            !picture.is_asset_cached(cx),
            "a document nobody is showing does not keep a decoded picture alive"
        );
    });
    close(&fixture, cx);
}

/// A picture a document named is retired with the document that named it.
///
/// The same rule as the picture the pane draws directly, on the other path a
/// picture reaches a document: the one its reading names.
#[gpui_kit::test]
async fn a_closed_document_gives_up_the_pictures_it_named(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    std::fs::write(
        fixture.root.join("README.md"),
        "![The diagram](diagram.png)\n",
    )
    .unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "README.md").await;
    assert!(
        draw_until(&fixture, cx, "document-media-0"),
        "the picture the document names is drawn"
    );

    let prepared = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.media.image("diagram.png"))
            .expect("the worker read the picture into this document")
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        prepared
            .clone()
            .get_render_image(window, cx)
            .expect("the toolkit decoded the bytes the read brought back");
        assert!(
            prepared.is_asset_cached(cx),
            "a picture the document names is the application's to keep"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-document", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            !prepared.is_asset_cached(cx),
            "a document nobody is showing does not keep a decoded picture alive"
        );
    });
    close(&fixture, cx);
}

/// A drawing is retired with the document that was showing it.
///
/// The SVG reading is the third path a picture reaches the document pane, and
/// it is the same picture the toolkit decodes and the application keeps.
#[gpui_kit::test]
async fn a_closed_document_gives_up_the_drawing_it_was_showing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\"/></svg>";
    std::fs::write(fixture.root.join("drawing.svg"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "drawing.svg").await;

    let drawing = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.reading.as_ref())
            .and_then(|reading| match reading {
                crate::document::Reading::Picture { image, .. } => Some(image.clone()),
                _ => None,
            })
            .expect("the file is read as the drawing it is")
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            drawing.is_asset_cached(cx),
            "a drawing the pane shows is the application's to keep"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-document", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            !drawing.is_asset_cached(cx),
            "a document nobody is showing does not keep a decoded drawing alive"
        );
    });
    close(&fixture, cx);
}

/// A read that answers after its document is gone publishes nothing.
///
/// The store a document's pictures live in goes with the document, so a read
/// that answers afterwards has nothing to publish into: it must not bring the
/// document back, and it must not leave a claim on a picture nobody is
/// showing behind.
#[gpui_kit::test]
async fn a_read_that_answers_after_its_document_is_gone_publishes_nothing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    let (repo, checkout) = fixture.view.read_with(cx, |app, _| {
        (
            app.navigation.repos[0].clone(),
            app.navigation.checkout(&fixture.checkout).unwrap().clone(),
        )
    });
    let view = fixture.view.downgrade();

    // The read is started, and the document goes before it answers: the store
    // its answer was for went with it.
    cx.update(|app| {
        let store = crate::document::media::MediaStore::new();
        let media = crate::document::media::DocumentMedia::new(
            repo,
            checkout,
            "README.md",
            Arc::downgrade(&store),
        );
        media.want_picture("diagram.png");
        media.prepare(view, app);
        drop(store);
    });
    cx.run_until_parked();

    assert!(
        fixture
            .view
            .read_with(cx, |app, _| app.document_pane.document_view.is_none()),
        "a read that arrives after its document is gone does not bring it back"
    );
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.document_pane.document_assets.claims()),
        0,
        "and it leaves no claim on a picture nobody is showing"
    );
    cx.update(|cx| {
        let picture = Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            ONE_PIXEL_PNG.to_vec(),
        ));
        assert!(
            !picture.is_asset_cached(cx),
            "and no decoded picture behind either"
        );
    });
    close(&fixture, cx);
}

/// A picture another window is showing is not retired with the first one.
///
/// Two pictures with the same bytes are one entry in the application's cache,
/// so a document that is closed must not take the picture away from a
/// document that is still showing it.
#[gpui_kit::test]
async fn a_picture_another_window_is_showing_is_not_retired_with_the_first(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.data"), ONE_PIXEL_PNG).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "diagram.data").await;

    // A second window over the same checkout, showing the same picture.
    let (other_handle, other_view) = open_second_window(&fixture, cx);
    cx.update_window(other_handle, |_, window, cx| {
        other_view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout_id = app
                .navigation
                .active_checkout
                .clone()
                .expect("the second window opened a checkout of its own");
            let checkout = app
                .navigation
                .checkout(&checkout_id)
                .cloned()
                .expect("and the checkout is there");
            app.request_document(repo, checkout, "diagram.data".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(other_handle, Duration::from_secs(20), |_, cx| {
        other_view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "diagram.data")
    })
    .await;

    let picture = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .open_document
            .as_ref()
            .and_then(|(_, preview)| preview.image())
            .cloned()
            .expect("the preview holds the picture the pane draws")
    });
    for handle in [fixture.handle, other_handle] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
    }
    cx.update(|cx| {
        assert!(
            picture.is_asset_cached(cx),
            "the picture two windows are showing is the application's to keep"
        );
    });

    // The first window gives its document up.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-document", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            picture.is_asset_cached(cx),
            "the second window is still showing it, so it is still the application's to keep"
        );
    });

    // And the second one does too.
    cx.update_window(other_handle, |_, window, cx| {
        window.click("close-document", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            !picture.is_asset_cached(cx),
            "and once nobody is showing it, it is retired"
        );
    });
    close_window(other_handle, &other_view, cx);
    close(&fixture, cx);
}

/// An SVG file opens as its drawing, and its markup is one click away.
///
/// The two readings are one document's two views, the way a Markdown file's
/// are: the drawing is what the file is, and the markup is what it says. The
/// drawing is drawn from the markup that was read, so the source beside it is
/// the same text and the markup is what a person edits.
#[gpui_kit::test]
async fn an_svg_file_opens_as_its_drawing_and_reads_as_source_on_request(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\"/></svg>";
    std::fs::write(fixture.root.join("drawing.svg"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "drawing.svg".into(), window, cx);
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
            .is_some_and(|(_, preview)| preview.path() == "drawing.svg")
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("document-picture").is_some(),
            "an SVG file is read as the drawing it is"
        );
        assert!(
            window.try_find("document-grammar").is_none(),
            "the drawing has no source grammar selector"
        );
        assert_eq!(
            window.find("document-toggle-reading").label(),
            Some("Read this document as its source"),
            "and the header offers the source it is not on"
        );
        // The source is still there, whole, for the other reading.
        let state = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .expect("a view")
            .state
            .clone();
        assert_eq!(state.read(cx).text().to_string(), source);
    })
    .unwrap();

    // The drawing holds the keyboard: a drawing has no caret, so the region
    // that holds it is what the keyboard talks to.
    let focus = fixture.view.read_with(cx, |app, _| {
        match app
            .document_pane
            .document_view
            .as_ref()
            .expect("a view")
            .reading
            .clone()
            .expect("a reading")
        {
            crate::document::Reading::Picture { focus, .. } => focus,
            crate::document::Reading::Markdown(_) => unreachable!("a drawing"),
            crate::document::Reading::Table { .. } => unreachable!("a drawing"),
        }
    });
    cx.update_window(fixture.handle, |_, window, _cx| {
        assert!(
            focus.is_focused(window),
            "the drawing is on screen and the keyboard is somewhere else"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("document-picture").is_none(),
            "the source reading is the editor"
        );
        assert!(
            window.try_find("document-grammar").is_some(),
            "the source reading offers a grammar selector"
        );
        assert_eq!(
            window.find("document-toggle-reading").label(),
            Some("Read this document as its preview"),
            "and the header offers the drawing it is not on"
        );
    })
    .unwrap();

    // And back again: the two readings are one document, not a re-read.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("document-picture").is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

/// A delimited file opens as its table, and its source is one click away.
///
/// The two readings are one document's two views, the way a Markdown file's
/// are: the table is what the file is, and the source is what it says. The table
/// is parsed from the text that was read, so the source beside it is the same
/// text and the source is what a person edits.
#[gpui_kit::test]
async fn a_delimited_file_opens_as_its_table_and_reads_as_source_on_request(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let source = "name,age\nAda,36\nGrace,45\n";
    std::fs::write(fixture.root.join("data.csv"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "data.csv".into(), window, cx);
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
            .is_some_and(|(_, preview)| preview.path() == "data.csv")
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("document-table").is_some(),
            "a delimited file is read as the table it is"
        );
        assert!(
            window.try_find("document-table-grid-row-0").is_some(),
            "the records under the header are drawn"
        );
        assert!(
            window
                .try_find("document-table-grid-change-header")
                .is_none(),
            "a document preview has no row-change column"
        );
        assert_eq!(
            window.find("document-reading-mode").label(),
            Some("Table · 2 rows · 2 columns")
        );
        assert_eq!(
            window.find("document-toggle-reading").label(),
            Some("Read this document as its source"),
            "and the header offers the source it is not on"
        );
        // The source is still there, whole, for the other reading.
        let state = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .expect("a view")
            .state
            .clone();
        assert_eq!(state.read(cx).text().to_string(), source);
    })
    .unwrap();

    // The table holds the keyboard: a grid has no caret, so the region that
    // holds it is what the keyboard talks to.
    let focus = fixture.view.read_with(cx, |app, _| {
        match app
            .document_pane
            .document_view
            .as_ref()
            .expect("a view")
            .reading
            .clone()
            .expect("a reading")
        {
            crate::document::Reading::Table { focus, .. } => focus,
            crate::document::Reading::Markdown(_) => unreachable!("a table"),
            crate::document::Reading::Picture { .. } => unreachable!("a table"),
        }
    });
    cx.update_window(fixture.handle, |_, window, _cx| {
        assert!(
            focus.is_focused(window),
            "the table is on screen and the keyboard is somewhere else"
        );
    })
    .unwrap();

    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("document-table").is_none(),
            "the source reading is the editor"
        );
        assert!(
            window.try_find("document-grammar").is_some(),
            "the source reading offers a grammar selector"
        );
        assert_eq!(
            window.find("document-toggle-reading").label(),
            Some("Read this document as its table"),
            "and the header offers the table it is not on"
        );
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("document-table").is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn saving_source_refreshes_table_and_unblocks_preview(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = fixture.root.join("events.csv");
    std::fs::write(&path, "id,value\n001,one\n").unwrap();
    open(cx, &fixture, "events.csv").await;
    let updated = "id,value\n001,one\n002,two\n";
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input(updated, cx);
        window.render_frame(cx);
        assert!(window.find("document-unsaved").visible());
        assert_eq!(
            window.find("document-toggle-reading").disabled(),
            Some(true)
        );
        window.click("save-document", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, doc)| doc.text() == Some(updated))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("document-unsaved").is_none());
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("document-table-counts").label(),
            Some("2 rows · 2 columns")
        );
        assert!(window.find("document-table-grid-row-1").visible());
        let app = fixture.view.read(cx);
        let view = app.document_pane.document_view.as_ref().unwrap();
        let Some(crate::document::Reading::Table { table, focus, .. }) = view.reading.as_ref()
        else {
            panic!("saved source did not rebuild the table");
        };
        assert_eq!(table.rows[1], ["002", "two"]);
        assert!(focus.is_focused(window));
    })
    .unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), updated);
    close(&fixture, cx);
}

/// A delimited file's change is read as a table, and the patch is one click
/// away.
///
/// A record is a line, so the patch of a `.csv` is a wall of wrapped text in
/// which no column lines up with the one above it. The table reads the same
/// change set as the two tables it compares, which is what says which cell
/// moved rather than which line did.
#[gpui_kit::test]
async fn a_delimited_files_change_is_read_as_a_table_and_as_its_patch(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(
        fixture.root.join("data.csv"),
        "name,age\nAda,36\nGrace,45\nBob,28\nLinus,99\n",
    )
    .unwrap();
    commit_all(&fixture.root, "delimited baseline");
    std::fs::write(
        fixture.root.join("data.csv"),
        "name,age\nAda,37\nGrace,45\nLinus,99\nOmega,50\n",
    )
    .unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("data.csv".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "data.csv".into()))
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("diff-table-strip").is_some(),
            "a delimited file's diff offers the other reading"
        );
        assert!(
            window.try_find("diff-table").is_none(),
            "and opens on the patch, which is the reading the pane always drew"
        );
        window.click("diff-toggle-table", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("diff-table").is_some(),
            "the change is read as the table it is"
        );
        assert!(
            window.try_find("diff-table-grid-row-0").is_some(),
            "the records of the new side are drawn"
        );
        assert_eq!(
            window.find("diff-table-grid-change-header").label(),
            Some("Change"),
            "the diff names its row-change column in text"
        );
        assert_eq!(
            window.find("diff-table-grid-change-0").label(),
            Some("Modified"),
            "a modified row is named without relying on its tint"
        );
        assert_eq!(
            window.find("diff-table-grid-change-2").label(),
            Some("Removed"),
            "a removed row is named without relying on its tint"
        );
        assert_eq!(
            window.find("diff-table-grid-change-4").label(),
            Some("Added"),
            "an added row is named without relying on its tint"
        );
        window.click("diff-toggle-table", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("diff-table").is_none(),
            "and the patch is still the other reading"
        );
        let table = std::sync::Arc::downgrade(
            &fixture
                .view
                .read(cx)
                .diff_pane
                .diff_table_comparison
                .as_ref()
                .unwrap()
                .1,
        );
        window.click("close-diff", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            table.upgrade().is_none(),
            "closing a patch kept its CSV comparison alive"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The keyboard belongs to the reading that is on screen.
///
/// The defect this pins is the direction, not the missing feature. A Markdown
/// document opened with the editor focused while the pane drew its reading, and
/// the header's toggle focused that same editor on the way *back* to the reading
/// — the one direction where the editor is not mounted. So the reading was drawn
/// with nothing focused and its source needed a click in its body before a
/// keystroke went anywhere.
///
/// What is asserted is where the two presses land, not what a selection looks
/// like: `secondary-a` then `secondary-c` are dispatched to whichever handle the
/// window holds, so a clipboard that changed is a keystroke that arrived. The
/// blurred case at the end is the control — the same two presses with no focus
/// leave the clipboard alone, which is what makes the two above them mean
/// something.
#[gpui_kit::test]
async fn the_keyboard_follows_the_reading_that_is_on_screen(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source = "# Heading\n\n- one\n- two\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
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
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;
    let (state, preview) = fixture.view.read_with(cx, |app, _| {
        let view = app.document_pane.document_view.as_ref().expect("a view");
        let preview = match view.reading.clone().expect("a reading") {
            crate::document::Reading::Markdown(preview) => preview,
            crate::document::Reading::Picture { .. } => unreachable!("a Markdown reading"),
            crate::document::Reading::Table { .. } => unreachable!("a Markdown reading"),
        };
        (view.state.clone(), preview)
    });
    let editor_id = state.entity_id();
    let reading_id = preview.entity_id();

    // It opens as a document, so the reading is what holds the keyboard and the
    // editor behind it holds nothing. The keyboard is asked for at the end of
    // the frame that opened the document, so it is read in the next one.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            preview.read(cx).focus_handle().is_focused(window),
            "a Markdown document opened with its reading on screen and the keyboard somewhere else"
        );
        assert!(
            !state.read(cx).focus_handle(cx).is_focused(window),
            "the editor behind the rendered reading kept the keyboard"
        );
    })
    .unwrap();

    // To the source: the keyboard follows it there, with no click in its body
    // first, and the reading that went away lets it go.
    let copied = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.click("document-toggle-reading", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(
                state.read(cx).focus_handle(cx).is_focused(window),
                "the source is on screen and the keyboard is not"
            );
            assert!(
                !preview.read(cx).focus_handle().is_focused(window),
                "the reading that went away kept the keyboard"
            );
            window.press("secondary-a", cx);
            let selected = state.read(cx).selected_text().to_string();
            window.press("secondary-c", cx);
            selected
        })
        .unwrap();
    assert_eq!(
        copied, source,
        "selecting and copying the source needed a click in the editor first"
    );
    assert_eq!(
        cx.read_from_clipboard().map(|item| item.text()),
        Some(Some(source.to_owned())),
        "the source reading did not copy itself"
    );

    // And back: the reading takes the keyboard again and the editor gives it up,
    // and the same two presses answer from the reading.
    let copied = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.click("document-toggle-reading", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(
                preview.read(cx).focus_handle().is_focused(window),
                "the reading is on screen and the keyboard is not"
            );
            assert!(
                !state.read(cx).focus_handle(cx).is_focused(window),
                "the hidden editor kept the keyboard behind the reading"
            );
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "nothing was copied".to_owned(),
            ));
            window.press("secondary-a", cx);
            window.press("secondary-c", cx);
            cx.read_from_clipboard().map(|item| item.text())
        })
        .unwrap();
    assert_ne!(
        copied,
        Some(Some("nothing was copied".to_owned())),
        "the reading on screen did not answer the keyboard"
    );

    // Two readings, one document: neither entity was rebuilt to change focus, and
    // the text behind the reading is the text it was opened with.
    assert_eq!(state.entity_id(), editor_id, "the editor was replaced");
    assert_eq!(preview.entity_id(), reading_id, "the reading was replaced");
    cx.read(|cx| {
        assert_eq!(
            state.read(cx).text().to_string(),
            source,
            "the document changed while the keyboard moved between its readings"
        );
    });

    // The control: with nothing focused the same two presses copy nothing, which
    // is what makes the two copies above evidence of a focused handle rather
    // than of a window that copies whatever is asked.
    cx.update_window(fixture.handle, |_, window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "nothing was copied".to_owned(),
        ));
        window.blur(cx);
        window.render_frame(cx);
        window.press("secondary-a", cx);
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().map(|item| item.text()),
            Some(Some("nothing was copied".to_owned())),
            "a copy with no focused handle on screen"
        );
    })
    .unwrap();

    // A file with no second reading is its editor, and the editor is what the
    // keyboard gets.
    std::fs::write(fixture.root.join("note.txt"), source).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "note.txt".into(), window, cx);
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
            .is_some_and(|(_, preview)| preview.path() == "note.txt")
    })
    .await;
    let plain = fixture.view.read_with(cx, |app, _| {
        let view = app.document_pane.document_view.as_ref().expect("a view");
        assert!(
            view.reading.is_none(),
            "a file that is neither Markdown nor a drawing grew a second reading"
        );
        view.state.clone()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            plain.read(cx).focus_handle(cx).is_focused(window),
            "a document with only a source did not take the keyboard"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn revisiting_markdown_refreshes_replaced_and_missing_pictures(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source = "![Old](first.png)\n\n![Missing](second.png)\n";
    let second = format!("document-media-{}", source.find("![Missing]").unwrap());
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    std::fs::write(fixture.root.join("next.txt"), "next").unwrap();
    std::fs::write(fixture.root.join("first.png"), ONE_PIXEL_PNG).unwrap();
    open(cx, &fixture, "README.md").await;
    assert!(draw_until(&fixture, cx, "document-media-0"));
    cx.run_until_parked();
    let (media, editor) = fixture.view.read_with(cx, |app, _| {
        let view = app.document_pane.document_view.as_ref().unwrap();
        assert_eq!(view.media.reads(), 2);
        assert!(view.media.image("second.png").is_none());
        (view.media.clone(), view.state.clone())
    });
    open(cx, &fixture, "next.txt").await;
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    assert!(
        media.image("first.png").is_none(),
        "hidden Markdown retained image bytes"
    );
    std::fs::write(fixture.root.join("second.png"), ONE_PIXEL_PNG).unwrap();
    std::fs::write(fixture.root.join("first.png"), b"not an image").unwrap();
    open(cx, &fixture, "README.md").await;
    assert!(draw_until(&fixture, cx, &second));
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        for _ in 0..4 {
            window.render_frame(cx);
        }
        let view = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .unwrap();
        assert_eq!(view.state, editor);
        assert!(view.media.image("first.png").is_none());
        assert_eq!(
            view.media.image("second.png").unwrap().bytes.as_slice(),
            ONE_PIXEL_PNG
        );
        assert_eq!(view.media.reads(), 4);
        assert_eq!(
            fixture.view.read(cx).document_pane.document_assets.claims(),
            1
        );
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        editor.update(cx, |editor, cx| {
            editor.replace_all("![New](third.png)\n".to_owned(), window, cx)
        });
        window.render_frame(cx);
        window.click("save-document", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .is_some_and(|v| !v.saving && !v.is_dirty())
    })
    .await;
    std::fs::write(fixture.root.join("third.png"), ONE_PIXEL_PNG).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            fixture.view.read(cx).document_pane.document_assets.claims(),
            0
        );
        window.click("document-toggle-reading", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "document-media-0"));
    fixture.view.read_with(cx, |app, _| {
        let view = app.document_pane.document_view.as_ref().unwrap();
        assert_eq!(view.media.reads(), 1);
        assert!(view.media.image("third.png").is_some());
        assert!(view.media.image("second.png").is_none());
    });
    close(&fixture, cx);
}

/// One real pixel, so a picture is bytes the toolkit's asset system can decode
/// rather than a file that merely exists.
const ONE_PIXEL_PNG: &[u8] = b"\
\x89PNG\r\n\x1a\n\
\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\
\x00\x00\x00\rIDAT\x78\x9c\x63\xf8\xcf\xc0\xf0\x1f\x00\x05\x00\x01\xff\x89\x99\x3d\x1d\
\x00\x00\x00\x00IEND\xaeB\x60\x82";

/// What a document cannot draw is said in a box of its own.
///
/// A video, an audio file and a file are three words standing where a picture
/// stands, so they stand off the text around them by the same air rather than
/// running into it: the toolkit measures an inline element as a root box, so the
/// air is inside the box. How much air is a drawing decision and is not pinned
/// here; that the words are a box is what makes the two answers one answer.
#[gpui_kit::test]
async fn what_a_document_cannot_draw_is_said_in_a_box_of_its_own(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let source =
        "![The demo](assets/demo.mp4)\n\n![The notes](notes.pdf)\n\n![The tone](bell.mp3)\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "README.md").await;

    for said in ["The demo", "The notes", "The tone"] {
        let at = source.find(&format!("![{said}]")).unwrap();
        // Said, and drawn by this module rather than by the toolkit's own answer
        // for an inline object it cannot draw.
        assert!(
            draw_until(&fixture, cx, &format!("document-media-said-{at}")),
            "{said} is not said in a box"
        );
        assert!(
            !draw_until(&fixture, cx, &format!("document-media-{at}")),
            "{said} is drawn as a picture that is there"
        );
    }
    // The words are still the words: the box changed where they stand, not what
    // they say, and what they say is what a selection of the reading copies.
    let reading = reading(&fixture, cx);
    for said in ["The demo", "The notes", "The tone"] {
        assert!(reading.contains(said), "{said} is not said: {reading}");
    }
    close(&fixture, cx);
}

/// A one-pixel SVG: the one picture a document names that is markup rather than
/// bytes with a header, so the format is decided by the name and nothing else.
const ONE_PIXEL_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1"/></svg>"#;

/// A document draws SVG beside every other picture.
///
/// The same path a PNG takes, and worth pinning because it is the one format
/// this window cannot decide from the bytes: an SVG has no header, so a name
/// that is not `.svg` for a file that is SVG is not a picture at all, and a name
/// that is `.svg` for a file that is not is still tried and still refused.
#[gpui_kit::test]
async fn a_rendered_document_draws_an_svg_beside_every_other_picture(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    std::fs::write(fixture.root.join("logo.svg"), ONE_PIXEL_SVG).unwrap();
    let source = "![The diagram](diagram.png)\n\n![The logo](logo.svg)\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    open(cx, &fixture, "README.md").await;

    for (said, name) in [("The diagram", "diagram.png"), ("The logo", "logo.svg")] {
        let id = format!(
            "document-media-{}",
            source.find(&format!("![{said}]")).unwrap()
        );
        assert!(
            draw_until(&fixture, cx, &id),
            "{said} is not drawn as a picture"
        );
        assert!(
            fixture.view.read_with(cx, |app, _| {
                app.document_pane
                    .document_view
                    .as_ref()
                    .is_some_and(|view| view.media.image(name).is_some())
            }),
            "{said} is drawn without the bytes a read brought back"
        );
    }
    // What the toolkit made of the markup, which is the claim an element id
    // cannot make on its own: the SVG was rasterized rather than laid out as
    // something it cannot draw.
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        let svg = fixture.view.read_with(cx, |app, _| {
            app.document_pane
                .document_view
                .as_ref()
                .and_then(|view| view.media.image("logo.svg"))
                .expect("the worker read the SVG into this document")
        });
        let decoded = svg
            .get_render_image(window, cx)
            .expect("the toolkit rasterized the SVG the read brought back");
        assert!(
            decoded.as_bytes(0).is_some_and(|pixels| !pixels.is_empty()),
            "the SVG was laid out rather than rasterized"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A rendered document draws the picture it names and says everything else.
///
/// The toolkit's own image path resolves a URL against the process rather than
/// against the document, so a README's picture arrived as an empty box; this is
/// the reading that answers for it. The two lines with no alt text are the half
/// that had nothing at all: a video this window cannot play, and a `../` that
/// leaves the checkout, each of which has to say what the document put there
/// rather than leave a blank where it was.
///
/// The picture is proved by what the toolkit decoded out of the bytes the read
/// brought back. An element id only says the element was built, which is exactly
/// what a picture that never arrived would also produce.
#[gpui_kit::test]
async fn a_rendered_document_draws_its_picture_and_says_what_it_cannot(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    let source = "# Pictures\n\n![The diagram](diagram.png)\n\n![](assets/demo.mp4)\n\n![](../outside.png)\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        });
    })
    .unwrap();
    // The window is driven to quiet without being drawn. Opening a document also
    // asks Git about the file it opened, so a frame drawn while that read is still
    // in flight is not the first frame — and the picture could have come back on
    // it. Parked first, the frame below is the first one there is.
    cx.run_until_parked();
    assert!(
        fixture.view.read_with(cx, |app, _| app
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "README.md")),
        "the document was not read"
    );

    // The picture is drawn from bytes the window holds, and those bytes arrive
    // from a worker rather than from the thread that draws.
    //
    // Which frame the picture turns up on is not something to pin: opening a
    // document also asks Git about the file it opened, so the scheduler may draw
    // a frame and run a read before this test asks it to. What holds either way
    // is the shape of the answer — the element and the store agree, so a picture
    // on screen is one this window read, and it was read once.
    let picture = format!("document-media-{}", source.find("![The diagram]").unwrap());
    assert!(
        draw_until(&fixture, cx, &picture),
        "a picture inside the checkout is drawn where the document names it"
    );
    assert!(
        fixture.view.read_with(cx, |app, _| app
            .document_pane
            .document_view
            .as_ref()
            .is_some_and(|view| view.media.image("diagram.png").is_some())),
        "the picture on screen is bytes this window holds, not bytes a frame went and got"
    );
    assert!(
        reading(&fixture, cx).contains("The diagram"),
        "the line stands in the picture's place, and is what it fell back to"
    );
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .document_pane
            .document_view
            .as_ref()
            .map_or(0, |view| view.media.reads())),
        1,
        "one picture named once is read once, however many frames were drawn"
    );

    // What the toolkit made of those bytes, which is the claim the element id
    // cannot make on its own: one pixel came out, four bytes of BGRA.
    cx.run_until_parked();
    let prepared = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.media.image("diagram.png"))
            .expect("the worker read the picture into this document")
    });
    assert_eq!(
        prepared.bytes.as_slice(),
        ONE_PIXEL_PNG,
        "what the document holds is the file it read, not a name it could reread"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        let decoded = prepared
            .get_render_image(window, cx)
            .expect("the toolkit decoded the bytes the read brought back");
        assert_eq!(
            decoded.as_bytes(0).map(<[u8]>::len),
            Some(4),
            "one pixel of the picture was decoded, not merely laid out"
        );
    })
    .unwrap();

    let reading = reading(&fixture, cx);
    assert!(
        reading.contains("The diagram"),
        "the alt text is the line that stands for a picture: {reading}"
    );
    assert!(
        reading.contains("Video: assets/demo.mp4"),
        "a video this window cannot play is named rather than left blank: {reading}"
    );
    assert!(
        reading.contains("Image: ../outside.png"),
        "a picture that reaches out of the checkout is named too: {reading}"
    );
    close(&fixture, cx);
}

/// Every picture the checkout will not hand over is said in words.
///
/// A name that climbs out of the checkout, an absolute one, one inside `.git`, a
/// link out of the checkout, a file that is not a picture whatever its name says,
/// one too large to hold whole and one that is not there: each of these was
/// answered in words before, because the drawing was handed a path and the
/// loader failed on it. They are refused here, before anything is read, and the
/// words are what the reading shows either way.
#[gpui_kit::test]
async fn a_picture_the_checkout_will_not_hand_over_is_said_in_words(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("elsewhere.png"), ONE_PIXEL_PNG).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("elsewhere.png"),
        fixture.root.join("linked.png"),
    )
    .unwrap();
    std::fs::write(
        fixture.root.join(".git/hooks/pre-commit.png"),
        ONE_PIXEL_PNG,
    )
    .unwrap();
    std::fs::write(fixture.root.join("notes.png"), "words, not pixels\n").unwrap();
    // Sparse, and one byte past the bound: the length is what is refused.
    std::fs::File::create(fixture.root.join("enormous.png"))
        .unwrap()
        .set_len((muster_core::files::MAX_RESOURCE_BYTES + 1) as u64)
        .unwrap();
    let said = [
        "The escaping one",
        "The absolute one",
        "The object store",
        "The link out",
        "The text file",
        "The enormous one",
        "The missing one",
    ];
    let urls = [
        "../outside.png",
        "/etc/passwd",
        ".git/hooks/pre-commit.png",
        "linked.png",
        "notes.png",
        "enormous.png",
        "absent.png",
    ];
    let mut source = String::new();
    for (said, url) in said.iter().zip(urls) {
        source.push_str(&format!("![{said}]({url})\n\n"));
    }
    std::fs::write(fixture.root.join("README.md"), &source).unwrap();

    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;
    // Every worker runs, so this is what the document looks like after the reads
    // that could have succeeded and did not.
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    assert!(
        fixture.view.read_with(cx, |app, _| {
            [
                ".git/hooks/pre-commit.png",
                "linked.png",
                "notes.png",
                "enormous.png",
                "absent.png",
            ]
            .iter()
            .all(|name| {
                app.document_pane
                    .document_view
                    .as_ref()
                    .is_none_or(|view| view.media.image(name).is_none())
            })
        }),
        "not one of those names came back with a picture to draw"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        for said in said {
            let id = format!(
                "document-media-{}",
                source.find(&format!("![{said}]")).unwrap()
            );
            assert!(
                window.try_find(id.clone()).is_none(),
                "{said} is not drawn as a picture"
            );
        }
    })
    .unwrap();
    let words = reading(&fixture, cx);
    for said in said {
        assert!(
            words.contains(said),
            "{said} is said in words instead: {words}"
        );
    }
    close(&fixture, cx);
}

/// The document a person is editing is a draft, and the two controls answer for
/// the file rather than for the window.
///
/// Everything the bar does is a claim about bytes: a save writes what the editor
/// holds and the file on disk is asked to say so afterwards, and a Cancel leaves
/// both the file and the editor as they were. The keyboard is the same two
/// controls, so each is answered by the key as well.
#[gpui_kit::test]
async fn an_edited_document_saves_or_throws_itself_away(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let file = fixture.root.join("notes.md");
    std::fs::write(&file, "# Notes\n").unwrap();
    open(cx, &fixture, "notes.md").await;
    // A Markdown document opens as its reading, so the source is asked for.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-toggle-reading", cx);
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(
        draw_until(&fixture, cx, "format-document"),
        "Code mode does not keep its footer visible"
    );
    assert!(
        !draw_until(&fixture, cx, "save-document"),
        "a clean document offers to save"
    );

    // Typed text, and the bar that says so.
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input("edited ", cx);
    })
    .unwrap();
    assert!(
        draw_until(&fixture, cx, "save-document"),
        "an edited document does not offer to be saved"
    );
    assert!(
        draw_until(&fixture, cx, "cancel-document"),
        "an edited document offers no way to change one's mind"
    );

    // Escape is the way out, and it leaves the file alone.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            editor_text(&fixture, cx),
            "# Notes\n",
            "the draft was not thrown away"
        );
    })
    .unwrap();
    assert!(
        draw_until(&fixture, cx, "format-document"),
        "Cancel hid the Code footer"
    );
    assert!(
        !draw_until(&fixture, cx, "save-document"),
        "a document nobody has edited still offers to be saved"
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# Notes\n",
        "Cancel wrote the file"
    );

    // The other way round: `⌘S` saves, and the file is what says so.
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input("edited ", cx);
        window.render_frame(cx);
        window.dispatch_keystroke(
            gpui_kit::Keystroke::parse(if cfg!(target_os = "macos") {
                "cmd-s"
            } else {
                "ctrl-s"
            })
            .unwrap(),
            cx,
        );
    })
    .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        if std::fs::read_to_string(&file).unwrap() == "# Notes\nedited " {
            break;
        }
    }
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# Notes\nedited ",
        "the save did not write what the editor held"
    );
    assert!(
        draw_until(&fixture, cx, "format-document"),
        "saving hid the Code footer"
    );
    assert!(
        !draw_until(&fixture, cx, "save-document"),
        "a saved document is still a draft"
    );
    let saved = fixture.view.read_with(cx, |app, cx| {
        app.document_pane
            .document_view
            .as_ref()
            .expect("the document is still open")
            .state
            .read(cx)
            .text()
            .to_string()
    });
    assert_eq!(saved, "# Notes\nedited ", "the editor lost what was saved");
    close(&fixture, cx);
}

/// A file with changes says so, and the button is what reads them.
///
/// The change list is Git's answer rather than the window's, so the button is
/// there exactly when Git has said this file is in it — and clicking it opens
/// that one file's diff rather than the whole change set. Nobody reads the
/// status before the file is opened: asking is what opening it does, so this
/// pins the button on a window where the ten-second tick has not come around.
#[gpui_kit::test]
async fn a_document_offers_the_changes_of_a_file_that_has_them(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("notes.md"), "# Notes\n").unwrap();
    std::fs::write(fixture.root.join("quiet.md"), "quiet\n").unwrap();
    commit_all(&fixture.root, "first");
    std::fs::write(fixture.root.join("notes.md"), "# Notes\nedited\n").unwrap();

    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });

    open(cx, &fixture, "notes.md").await;
    assert!(
        draw_until(&fixture, cx, "document-open-changes"),
        "a file with changes offers no way to read them"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("document-open-changes", cx);
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(
        fixture
            .view
            .read_with(cx, |app, _| app.diff_pane.open_diff.clone()),
        Some((fixture.checkout.clone(), Some("notes.md".into()))),
        "the button did not open this file's changes"
    );
    assert!(
        fixture
            .view
            .read_with(cx, |app, _| app.document_pane.open_document.is_none()),
        "the document and its changes are one panel, and it shows the changes"
    );
    close(&fixture, cx);
}

/// A file's changes offer the source the other way round, unless Git removed it.
///
/// The same gesture read from the other pane: the changes of one file are the
/// document of that file, and the button is what says so. What decides it is
/// whether the file is still on disk, and that is Git's letter rather than the
/// window's guess — a change that removed the file has nothing behind the path
/// to open, so the pane says nothing rather than a read that can only fail.
#[gpui_kit::test]
async fn a_files_changes_offer_the_source_of_a_file_that_is_on_disk(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("notes.md"), "# Notes\n").unwrap();
    std::fs::write(fixture.root.join("gone.md"), "gone\n").unwrap();
    commit_all(&fixture.root, "first");
    std::fs::write(fixture.root.join("notes.md"), "# Notes\nedited\n").unwrap();
    std::fs::remove_file(fixture.root.join("gone.md")).unwrap();

    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    read_status(&fixture, &fixture.checkout, cx).await;

    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("notes.md".into()), cx)
    });
    assert!(
        draw_until(&fixture, cx, "diff-open-source-notes.md"),
        "a file that is on disk offers no way to read it"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("diff-open-source-notes.md", cx);
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "notes.md")
    })
    .await;
    assert!(
        fixture
            .view
            .read_with(cx, |app, _| app.diff_pane.open_diff.is_none()),
        "the document and its changes are one panel, and it shows the document"
    );

    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("gone.md".into()), cx)
    });
    assert!(
        !draw_until(&fixture, cx, "diff-open-source-gone.md"),
        "a removed file offers a source it does not have"
    );
    close(&fixture, cx);
}
#[gpui_kit::test]
async fn a_change_set_header_opens_the_working_file_in_the_editor(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("live.rs"), "fn before() {}\n").unwrap();
    std::fs::write(fixture.root.join("gone.rs"), "fn gone() {}\n").unwrap();
    commit_all(&fixture.root, "track files");
    std::fs::write(fixture.root.join("live.rs"), "fn after() {}\n").unwrap();
    std::fs::remove_file(fixture.root.join("gone.rs")).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
        app.open_changes(&fixture.checkout, None, cx);
    });
    read_status(&fixture, &fixture.checkout, cx).await;
    assert!(draw_until(&fixture, cx, "diff-file-gone.rs"));
    assert!(draw_until(&fixture, cx, "diff-open-file-live.rs"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.try_find("diff-open-file-gone.rs").is_none());
        window.click("diff-copy-path-gone.rs", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("gone.rs")
        );
        assert!(!fixture
            .view
            .read(cx)
            .diff_pane
            .expanded_diffs
            .contains(&(fixture.checkout.clone(), "gone.rs".into())));
        window.right_click("diff-file-gone.rs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.within("items").find(3usize).disabled(), Some(true));
        window.within("items").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let expected = fixture
            .view
            .read(cx)
            .document_copy_path(&fixture.checkout, "gone.rs");
        assert_eq!(cx.read_from_clipboard().unwrap().text(), expected);
        assert!(window.try_find("items").is_none());
        window.click("diff-file-live.rs", cx);
        assert!(fixture
            .view
            .read(cx)
            .diff_pane
            .expanded_diffs
            .contains(&(fixture.checkout.clone(), "live.rs".into())));
    })
    .unwrap();
    let key = (fixture.checkout.clone(), "live.rs".to_owned());
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-open-file-live.rs", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(checkout, preview)| {
                checkout == &fixture.checkout && preview.path() == "live.rs"
            })
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(app.diff_pane.open_diff.is_none());
        assert!(
            app.diff_pane.expanded_diffs.contains(&key),
            "the editor button did not fold the file"
        );
    });
    close(&fixture, cx);
}

/// Open one document of the fixture's checkout and wait for the file to be read.
async fn open(cx: &mut TestAppContext, fixture: &GitFixture, path: &str) {
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, path.into(), window, cx);
        })
    })
    .unwrap();
    let path = path.to_owned();
    cx.wait_for(fixture.handle, Duration::from_secs(20), move |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == path)
    })
    .await;
}

#[gpui_kit::test]
async fn closing_the_only_focused_editor_releases_its_input(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("focused.txt"), "contents").unwrap();
    open(cx, &fixture, "focused.txt").await;
    assert!(draw_until(&fixture, cx, "close-document"));
    let weak = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            click_editor(&fixture, window, cx);
            let editor = &fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state;
            assert!(editor.read(cx).focus_handle(cx).is_focused(window));
            let weak = editor.downgrade();
            window.click("close-document", cx);
            weak
        })
        .unwrap();
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    assert!(weak.upgrade().is_none());
    close(&fixture, cx);
}

/// One window and owner for the entire run, so leftover rows, editors and
/// PTYs cannot be hidden by constructing a new app between iterations.
#[gpui_kit::test]
#[ignore = "repeated real PTY and document lifecycle probe; run serially"]
async fn soak_session_and_document_turnover(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for round in 0..100 {
        let name = format!("cycle-{round}.txt");
        std::fs::write(fixture.root.join(&name), "text 界\n".repeat(256)).unwrap();
        open(cx, &fixture, &name).await;
        assert!(draw_until(&fixture, cx, "close-document"));
        let (editor, media, id) = cx
            .update_window(fixture.handle, |_, window, cx| {
                window.render_frame(cx);
                let doc = fixture
                    .view
                    .read(cx)
                    .document_pane
                    .document_view
                    .as_ref()
                    .unwrap();
                let editor = doc.state.downgrade();
                let media = Arc::downgrade(&doc.media);
                window.click("close-document", cx);
                window.render_frame(cx);
                let id = fixture.view.update(cx, |app, cx| {
                    let mut request = app.prepare_terminal(&fixture.checkout, cx).unwrap();
                    request.program = Some("/bin/cat".into());
                    request.args = Some(Vec::new());
                    let id = request.id.clone();
                    app.start_terminal(request, window, cx);
                    id
                });
                (editor, media, id)
            })
            .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
            fixture
                .view
                .read(cx)
                .terminals_state
                .terminals
                .contains_key(&id)
        })
        .await;
        let shell = cx
            .update_window(fixture.handle, |_, window, cx| {
                window.render_frame(cx);
                let shell = &fixture.view.read(cx).terminals_state.terminals[&id].shell;
                shell.session.send_text("\x04").unwrap();
                Arc::downgrade(shell)
            })
            .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
            let terminal = &fixture.view.read(cx).terminals_state.terminals[&id];
            matches!(
                terminal.shell.session.status().shell,
                ShellState::Exited { .. }
            )
        })
        .await;
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture
                .view
                .update(cx, |app, cx| app.close_exited_terminals(window, cx));
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
            fixture.view.read(cx).terminals_state.terminals.is_empty()
        })
        .await;
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
        cx.update_window(fixture.handle, |_, _, cx| {
            let app = fixture.view.read(cx);
            assert!(app.navigation.pending.is_empty());
            assert!(app.navigation.views.is_empty());
            assert!(app.navigation.session(&id).is_none());
            assert!(app.document_pane.drafts.is_empty() && app.document_pane.parked.is_empty());
            assert!(app.files_panel.file_loading.is_empty());
            assert!(media.upgrade().is_none(), "media retained at {round}");
            assert!(shell.upgrade().is_none(), "shell retained at {round}");
            assert!(editor.upgrade().is_none(), "editor retained at {round}");
        })
        .unwrap();
        if (round + 1) % 25 == 0 {
            eprintln!("completed {} turnover cycles", round + 1);
        }
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn navigating_keeps_both_editors_and_only_close_asks_for_a_decision(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    let open_path = |path: &'static str, cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                app.request_document(repo, checkout, path.to_owned(), window, cx);
            });
        })
        .unwrap();
    };
    open_path("first.txt", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    let (editor, caret) = cx
        .update_window(fixture.handle, |_, window, cx| {
            click_editor(&fixture, window, cx);
            window.input(" edited", cx);
            let editor = fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            let caret = editor.read(cx).cursor();
            (editor, caret)
        })
        .unwrap();
    open_path("second.txt", cx);
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        window.render_frame(cx);
        for name in ["first.txt", "second.txt"] {
            assert!(window
                .find(format!("select-item-{name} (edited)"))
                .visible());
        }
        window.click("select-item-first.txt (edited)", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state,
            editor
        );
        assert_eq!(editor.read(cx).cursor(), caret);
        assert_eq!(editor_text(&fixture, cx), "original edited");
        window.click("close-document", cx);
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert_eq!(
        cx.update_window(fixture.handle, |_, _, cx| editor_text(&fixture, cx))
            .unwrap(),
        "original edited"
    );
    open_path("second.txt", cx);
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "destination draft");
        window.click("close-view-first.txt", cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Discard", cx);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(editor_text(&fixture, cx), "destination draft");
        assert!(fixture.view.read(cx).document_pane.drafts.is_empty());
    })
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("second.txt")).unwrap(),
        "destination"
    );
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "second.txt")
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout],
            "second.txt"
        );
    });
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original"
    );
    close(&fixture, cx);
}

async fn edit_test_buffer(
    fixture: &GitFixture,
    checkout: &str,
    name: &str,
    suffix: &str,
    cx: &mut TestAppContext,
) {
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let (repo, checkout) = app.document_source(checkout).unwrap();
            app.request_document(repo, checkout, name.into(), window, cx);
        });
    })
    .unwrap();
    assert!(draw_until(fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        click_editor(fixture, window, cx);
        window.input(suffix, cx);
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn missing_worktree_keeps_a_background_draft_reachable_until_restored(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let (linked, root) = add_worktree(&fixture, cx);
    let file = "unsaved.txt";
    std::fs::write(root.join(file), "original").unwrap();
    std::fs::write(root.join("unopened.txt"), "not cached").unwrap();
    std::fs::write(fixture.root.join("other.txt"), "other").unwrap();
    edit_test_buffer(&fixture, &linked, file, " draft", cx).await;
    open(cx, &fixture, "other.txt").await;
    let offline = root.with_file_name("temporarily-offline");
    std::fs::rename(&root, &offline).unwrap();
    let refresh = |cx: &mut TestAppContext| {
        let current = navigation::open_directory(&fixture.root).unwrap();
        fixture.view.update(cx, |app, cx| {
            app.navigation.merge(current, false);
            cx.notify();
        });
    };
    refresh(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            assert!(app.navigation.checkout(&linked).unwrap().is_missing);
            assert!(!app.navigation.select_checkout(&linked));
            let (repo, checkout) = app.document_source(&linked).unwrap();
            app.request_document(repo, checkout, "unopened.txt".into(), window, cx);
            assert_eq!(
                app.navigation.active_checkout.as_ref(),
                Some(&fixture.checkout)
            );
            assert!(app.files_panel.file_loading.is_empty());
            assert!(app.document_pane.has_drafts_in(&linked));
        });
        assert!(window.try_find(format!("new-terminal-{linked}")).is_none());
        window.click("select-item-unsaved.txt (edited)", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "original draft");
        let app = fixture.view.read(cx);
        assert_eq!(app.navigation.active_checkout.as_ref(), Some(&linked));
        assert!(app.files_panel.file_loading.is_empty());
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("save-document", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        let app = fixture.view.read(cx);
        app.interaction.toasts.latest_error().is_some()
            && app
                .document_pane
                .document_view
                .as_ref()
                .is_some_and(|view| !view.saving && view.is_dirty())
    })
    .await;
    assert!(!root.exists());
    std::fs::rename(&offline, &root).unwrap();
    refresh(cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("save-document", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).document_pane.has_drafts_in(&linked)
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(root.join(file)).unwrap(),
        "original draft"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("other.txt")).unwrap(),
        "other"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn dismissing_a_missing_worktree_rechecks_unsaved_documents(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (linked, root) = add_worktree(&fixture, cx);
    std::fs::write(root.join("draft.txt"), "base").unwrap();
    edit_test_buffer(&fixture, &linked, "draft.txt", " edits", cx).await;
    fixture.view.update(cx, |app, cx| {
        let checkout = app
            .navigation
            .repos
            .iter_mut()
            .flat_map(|r| &mut r.checkouts)
            .find(|item| item.id == linked)
            .unwrap();
        checkout.is_missing = true;
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.request_dismiss_missing_checkout(&linked, window, cx)
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Remove checkout", cx);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        assert!(app.navigation.checkout(&linked).is_some());
        assert!(app.document_pane.has_drafts_in(&linked));
        assert_eq!(editor_text(&fixture, cx), "base edits");
        assert!(!app.navigation.archived.contains(&linked));
        window.click("close-view-draft.txt", cx);
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Discard", cx);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.request_dismiss_missing_checkout(&linked, window, cx)
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Remove checkout", cx);
    cx.run_until_parked();
    // Hiding suppresses the stale registration, it does not prune Git.
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.archived.contains(&linked));
        assert_eq!(
            app.navigation.active_checkout.as_ref(),
            Some(&fixture.checkout)
        );
        assert!(!app.document_pane.has_drafts_in(&linked));
    });
    assert_eq!(
        std::fs::read_to_string(root.join("draft.txt")).unwrap(),
        "base"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn only_the_focused_editor_can_discard_with_plain_escape(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = fixture.root.join("focus.rs");
    std::fs::write(&path, "base").unwrap();
    edit_test_buffer(&fixture, &fixture.checkout, "focus.rs", " draft", cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-escape"
            } else {
                "ctrl-shift-escape"
            },
            cx,
        );
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-s"
            } else {
                "ctrl-shift-s"
            },
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "base draft");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "base");
        assert!(fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .is_dirty());
        window.blur(cx);
        window.focus_next(cx);
        window.render_frame(cx);
        let row = "select-item-focus.rs (edited)";
        for _ in 0..40 {
            if window.find(row).focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(window.find(row).focused(), Some(true));
        assert_eq!(
            window.find(row).label(),
            Some("unsaved edits in main: focus.rs (edited)")
        );
        assert_eq!(
            window.find("close-view-focus.rs").label(),
            Some("Close focus.rs")
        );
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert_eq!(editor_text(&fixture, cx), "base draft");
        click_editor(&fixture, window, cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-p"
            } else {
                "ctrl-shift-p"
            },
            cx,
        );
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
        let editor = &fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state;
        assert!(editor.read(cx).focus_handle(cx).is_focused(window));
        assert_eq!(editor_text(&fixture, cx), "base draft");
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(editor_text(&fixture, cx), "base");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_hidden_or_collapsed_note_does_not_block_commands(cx: &mut TestAppContext) {
    let fixture = open_lane(cx, "one\ntwo\nthree\n", false).await;
    let command = if cfg!(target_os = "macos") {
        "cmd-shift-p"
    } else {
        "ctrl-shift-p"
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(("review-new", 2usize), cx);
        window.render_frame(cx);
        window.input("Keep me", cx);
        window.press(command, cx);
        assert!(!window.has_active_dialog(cx));
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.find("resume-review-note").visible());
        window.press(command, cx);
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
        let app = fixture.view.read(cx);
        assert!(app
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .focus_handle(cx)
            .is_focused(window));
        window.press("alt-enter", cx);
        window.render_frame(cx);
        window.click("close-diff", cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert!(!draft.collapsed);
        assert_eq!(draft.input.read(cx).value().as_str(), "Keep me");
        fixture
            .view
            .update(cx, |app, cx| assert!(app.commands_available(window, cx)));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn quit_counts_all_worktrees_cancel_preserves_and_save_all_validates_each_path(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    let (other, root) = super::add_worktree(&fixture, cx);
    let name = "draft.txt";
    let first = fixture.root.join(name);
    let second = root.join(name);
    std::fs::write(&first, "main").unwrap();
    std::fs::write(&second, "other").unwrap();
    edit_test_buffer(&fixture, &fixture.checkout, name, " one", cx).await;
    edit_test_buffer(&fixture, &other, name, " two", cx).await;
    let ask = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture
                .view
                .update(cx, |app, cx| app.request_app_quit(window, cx));
        })
        .unwrap();
        assert_eq!(
            confirmation_labels(&fixture, cx),
            ["Cancel", "Save all", "Discard all"]
        );
        cx.update_window(fixture.handle, |_, window, _| {
            let detail = window.find("confirmation-detail");
            let paths = detail.label().unwrap();
            assert!(
                paths.contains(first.to_str().unwrap()) && paths.contains(second.to_str().unwrap()),
                "{paths}"
            );
        })
        .unwrap();
    };
    assert!(!confirmation_open(fixture.handle, cx));
    ask(cx);
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "main");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "other");
    std::fs::write(&first, "external").unwrap();
    ask(cx);
    answer_confirmation(fixture.handle, "Save all", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .pending_document_transition
            .is_none()
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.interaction.closing);
        assert!(app.document_pane.has_drafts_in(&fixture.checkout));
        assert!(app.document_pane.has_drafts_in(&other));
    });
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "external");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "other");
    std::fs::write(&first, "main").unwrap();
    // Stop before quitting the test harness. Exercise the production batch
    // path with a completion callback instead of terminating the app.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.request_document_decision(
                crate::document::Decision::All,
                Box::new(|app, _, cx| {
                    app.clear_document(cx);
                    cx.notify();
                }),
                window,
                cx,
            )
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Save all", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .document_target
            .is_none()
    })
    .await;
    assert_eq!(std::fs::read_to_string(first).unwrap(), "main one");
    assert_eq!(std::fs::read_to_string(second).unwrap(), "other two");
    assert!(fixture
        .view
        .read_with(cx, |app, _| app.document_pane.drafts.is_empty()));
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn save_all_rechecks_edits_made_while_another_file_is_being_written(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for name in ["background.txt", "active.txt"] {
        std::fs::write(fixture.root.join(name), "base").unwrap();
        edit_test_buffer(&fixture, &fixture.checkout, name, " draft", cx).await;
    }
    let completed = Rc::new(std::cell::Cell::new(false));
    cx.update_window(fixture.handle, |_, window, cx| {
        let done = completed.clone();
        fixture.view.update(cx, |app, cx| {
            app.request_document_decision(
                crate::document::Decision::All,
                Box::new(move |_, _, _| done.set(true)),
                window,
                cx,
            );
        });
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        ["Cancel", "Save all", "Discard all"]
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        // Deliver the edit in this turn, before the worker can report its result.
        window
            .within("dialog")
            .click(("confirmation-choice", 1usize), cx);
        let editor = fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        editor.update(cx, |editor, cx| {
            editor.replace_all("base draft plus more".to_owned(), window, cx)
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        let pane = &fixture.view.read(cx).document_pane;
        pane.drafts.is_empty()
            && (pane.pending_document_transition.is_none() || pane.document_transition_prompted)
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("background.txt")).unwrap(),
        "base draft"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("active.txt")).unwrap(),
        "base"
    );
    assert!(!completed.get());
    assert_eq!(
        confirmation_labels(&fixture, cx),
        ["Cancel", "Save", "Discard"]
    );
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, cx| {
        let editor = app.document_pane.document_view.as_ref().unwrap();
        assert!(editor.is_dirty());
        assert_eq!(
            editor.state.read(cx).text().to_string(),
            "base draft plus more"
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn save_all_stops_on_a_missing_file_and_retains_the_unwritten_buffers(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    // Inactive files save in reverse key order, followed by the visible one.
    for name in ["z.txt", "b.txt", "a.txt"] {
        std::fs::write(fixture.root.join(name), "base").unwrap();
        edit_test_buffer(&fixture, &fixture.checkout, name, " draft", cx).await;
    }
    let missing = fixture.root.join("b.txt");
    let moved = fixture.root.join("moved.txt");
    std::fs::rename(&missing, &moved).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Save all", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .pending_document_transition
            .is_none()
    })
    .await;
    assert!(!missing.exists());
    assert_eq!(std::fs::read_to_string(&moved).unwrap(), "base");
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("z.txt")).unwrap(),
        "base draft"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("a.txt")).unwrap(),
        "base"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.interaction.closing);
        assert!(app.document_pane.has_drafts_in(&fixture.checkout));
        assert_eq!(app.document_pane.drafts.len(), 1);
        assert!(app
            .interaction
            .toasts
            .latest_error()
            .unwrap()
            .contains("b.txt"));
    });
    open(cx, &fixture, "b.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "base draft");
        std::fs::rename(&moved, &missing).unwrap();
        window.click("save-document", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .is_some_and(|view| !view.saving && !view.is_dirty())
    })
    .await;
    assert_eq!(std::fs::read_to_string(&missing).unwrap(), "base draft");
    open(cx, &fixture, "a.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "base draft");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_background_close_can_save_with_an_unrelated_dirty_editor_and_no_extra_prompt(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(fixture.root.join(name), "base").unwrap();
        edit_test_buffer(&fixture, &fixture.checkout, name, " draft", cx).await;
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        let dot = window.find("item-state-one.txt (edited)").bounds();
        let close = window.find("close-view-one.txt").bounds();
        assert!(dot.right() <= close.left(), "{dot:?} vs {close:?}");
        window.click("close-view-one.txt", cx);
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        ["Cancel", "Save", "Discard"]
    );
    answer_confirmation(fixture.handle, "Save", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.drafts.is_empty()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("select-item-one.txt (edited)").is_none());
        assert_eq!(
            window.find("select-item-two.txt (edited)").selected(),
            Some(true)
        );
        assert_eq!(editor_text(&fixture, cx), "base draft");
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("one.txt")).unwrap(),
        "base draft"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("two.txt")).unwrap(),
        "base"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn inactive_edits_survive_cache_pressure_and_discard_all_does_not_write(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(fixture.root.join(name), "base").unwrap();
        edit_test_buffer(&fixture, &fixture.checkout, name, " draft", cx).await;
    }
    for i in 0..10 {
        let name = format!("read-{i}.txt");
        std::fs::write(fixture.root.join(&name), "clean").unwrap();
        open(cx, &fixture, &name).await;
        assert!(draw_until(&fixture, cx, "copy-document-path"));
    }
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.document_pane.parked.len(), 8);
        assert_eq!(app.document_pane.drafts.len(), 2);
    });
    open(cx, &fixture, "one.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "base draft");
        fixture.view.update(cx, |app, cx| {
            app.request_document_decision(
                crate::document::Decision::All,
                Box::new(|_, _, cx| cx.notify()),
                window,
                cx,
            );
        });
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        ["Cancel", "Save all", "Discard all"]
    );
    answer_confirmation(fixture.handle, "Discard all", cx);
    cx.run_until_parked();
    assert!(!fixture.view.read_with(cx, |app, _| app
        .document_pane
        .has_drafts_in(&fixture.checkout)));
    for name in ["one.txt", "two.txt"] {
        assert_eq!(
            std::fs::read_to_string(fixture.root.join(name)).unwrap(),
            "base"
        );
    }
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn app_quit_waits_for_dirty_document_decisions(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
    })
    .unwrap();
    cx.update(crate::menus::install);
    cx.update_window(fixture.handle, |_, window, cx| window.press("cmd-q", cx))
        .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert!(fixture.view.read_with(cx, |app, _| app
        .document_pane
        .document_view
        .as_ref()
        .unwrap()
        .is_dirty()));
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn quick_find_opens_the_highlighted_duplicate_and_updates_the_tree(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for folder in ["api", "web"] {
        let parent = fixture.root.join(folder);
        std::fs::create_dir_all(&parent).unwrap();
        std::fs::write(parent.join("main.rs"), folder).unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("inspector-find-files", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("main.rs", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, _| {
        window.try_find("quick-file-1").is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        let second = gpui_kit::component::IndexPath::new(1);
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(window.find(second).selected(), Some(true));
        assert_eq!(window.find(second).label(), Some("web/main.rs"));
        window.press("enter", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .selected_file
            .get(&fixture.checkout)
            .is_some_and(|path| path == "web/main.rs")
    })
    .await;
    assert_eq!(
        fixture.view.read_with(cx, |app, _| {
            app.document_pane
                .open_document
                .as_ref()
                .unwrap()
                .1
                .text()
                .unwrap()
                .to_owned()
        }),
        "web"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn quick_find_rechecks_its_checkout_after_waiting_for_format(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (other, root) = add_worktree(&fixture, cx);
    let target = "result.txt";
    std::fs::write(fixture.root.join(target), "original worktree").unwrap();
    std::fs::write(root.join(target), "other worktree").unwrap();
    std::fs::write(fixture.root.join("active.txt"), "active").unwrap();
    edit_test_buffer(&fixture, &fixture.checkout, "active.txt", " draft", cx).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, _| {
            app.document_pane.document_view.as_mut().unwrap().formatting = true;
        });
        window.click("inspector-find-files", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.input(target, cx))
        .unwrap();
    assert!(draw_until(&fixture, cx, "quick-file-0"));
    cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            assert!(app.document_pane.pending_document_transition.is_some());
            assert!(app.navigation.select_checkout(&other));
            app.document_pane.document_view.as_mut().unwrap().formatting = false;
            app.continue_document_transition(window, cx);
            assert_eq!(app.navigation.active_checkout.as_ref(), Some(&other));
            assert!(app.document_pane.pending_document_transition.is_none());
            assert!(!app
                .files_panel
                .file_loading
                .iter()
                .any(|(_, path)| path == target));
            assert!(app.document_pane.has_drafts_in(&fixture.checkout));
            assert_eq!(
                app.files_panel.selected_file[&fixture.checkout],
                "active.txt"
            );
            assert!(!app.files_panel.selected_file.contains_key(&other));
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn quick_find_narrows_past_the_first_hundred_results(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for n in 0..=muster_core::files::MAX_QUICK_FIND_RESULTS {
        std::fs::write(fixture.root.join(format!("sample-{n:03}.txt")), "earlier").unwrap();
    }
    std::fs::write(fixture.root.join("sample-final.txt"), "last").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("inspector-find-files", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.input("sample-", cx))
        .unwrap();
    assert!(draw_until(&fixture, cx, "quick-file-1"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert_eq!(
            window.find(gpui_kit::component::IndexPath::new(0)).label(),
            Some("sample-000.txt")
        );
        window.press("down", cx);
        window.input("FINAL", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "quick-find-footer"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert_eq!(
            window.find(gpui_kit::component::IndexPath::new(0)).label(),
            Some("sample-final.txt")
        );
        assert!(window.try_find("quick-file-1").is_none());
        window.press("enter", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout],
            "sample-final.txt"
        );
        assert_eq!(
            app.document_pane.open_document.as_ref().unwrap().1.text(),
            Some("last")
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn quick_find_searches_only_the_active_worktree(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "src/needle.txt";
    let (worktree, worktree_path) = add_worktree(&fixture, cx);
    std::fs::write(fixture.root.join("parent-only.txt"), "other checkout").unwrap();
    std::fs::create_dir(worktree_path.join("src")).unwrap();
    std::fs::write(worktree_path.join(path), "active checkout").unwrap();
    let (shortcut, select_all) = if cfg!(target_os = "macos") {
        ("cmd-shift-p", "cmd-a")
    } else {
        ("ctrl-shift-p", "ctrl-a")
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.click(
            SharedString::from(format!("select-checkout-{worktree}")),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            fixture.view.read(cx).navigation.active_checkout.as_deref(),
            Some(worktree.as_str())
        );
        window.press(shortcut, cx);
        assert!(
            window.has_active_dialog(cx),
            "open the workspace command palette"
        );
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("find files", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(
            window.has_active_dialog(cx),
            "replace the palette with the file picker"
        );
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, _| {
        window
            .try_find("quick-find-empty")
            .is_some_and(|element| element.label() == Some("Type a file name or path."))
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("parent-only", cx)
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, _| {
        window
            .try_find("quick-find-empty")
            .is_some_and(|element| element.label() == Some("No matching files."))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press("enter", cx);
        assert!(window.has_active_dialog(cx));
        window.press(select_all, cx);
        window.input("SRC/NEEDLE", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, _| {
        window.try_find("quick-find-empty").is_none()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(checkout, file)| checkout == &worktree && file.path() == path)
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.files_panel.selected_file[&worktree], path);
        assert!(!app
            .files_panel
            .selected_file
            .contains_key(&fixture.checkout));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(!window.has_active_dialog(cx))
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn command_palette_new_terminal_respects_the_document_draft(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "draft.txt";
    std::fs::write(fixture.root.join(path), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, path.into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.document_view.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
    })
    .unwrap();

    let shortcut = if cfg!(target_os = "macos") {
        "cmd-shift-p"
    } else {
        "ctrl-shift-p"
    };
    let select_new_terminal = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| window.press(shortcut, cx))
            .unwrap();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.input("new terminal", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        assert!(!confirmation_open(fixture.handle, cx));
        fixture.view.read_with(cx, |app, _| {
            assert!(
                app.dialogs.command_palette.is_none(),
                "close the palette first"
            );
            assert!(app
                .document_pane
                .drafts
                .contains_key(&(fixture.checkout.clone(), path.into())));
        });
    };
    select_new_terminal(cx);
    assert_eq!(
        std::fs::read_to_string(fixture.root.join(path)).unwrap(),
        "original"
    );
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).terminals_state.terminals.len() == 1
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        let id = app.navigation.active_session.as_ref().unwrap();
        assert_eq!(
            app.terminals_state.terminals[id].checkout_id,
            fixture.checkout
        );
        assert!(app.document_pane.open_document.is_none());
    });
    assert_eq!(
        std::fs::read_to_string(fixture.root.join(path)).unwrap(),
        "original"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn dirty_document_window_close_can_be_cancelled(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    assert!(fixture.view.read_with(cx, |app, _| app
        .document_pane
        .document_view
        .as_ref()
        .unwrap()
        .is_dirty()));
    assert_eq!(
        fixture.view.read_with(cx, |app, cx| app
            .document_pane
            .document_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .text()
            .to_string()),
        "original draft"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn dirty_document_save_conflict_keeps_draft_and_pending_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "close-document"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-document", cx)
    })
    .unwrap();
    std::fs::write(fixture.root.join("first.txt"), "external edit").unwrap();
    answer_confirmation(fixture.handle, "Save", cx);
    cx.run_until_parked();
    // The refusal is the window's toast rather than a line in the action bar: the bar
    // is Legacy's, and it says what the draft needs rather than what went wrong.
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .interaction
            .toasts
            .latest_error()
            .map(str::to_owned)),
        Some("file changed on disk; reload it before saving".to_owned())
    );
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(
            app.document_pane.document_target.as_ref().unwrap().1,
            "first.txt"
        );
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
        assert!(app.document_pane.pending_document_transition.is_some());
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout],
            "first.txt"
        );
        assert_eq!(
            app.document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state
                .read(cx)
                .text()
                .to_string(),
            "original draft"
        );
    });
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "external edit"
    );
    assert!(draw_until(&fixture, cx, "stay-in-document"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(gpui_kit::ElementId::from("stay-in-document"), cx);
    })
    .unwrap();
    assert!(fixture.view.read_with(cx, |app, _| app
        .document_pane
        .pending_document_transition
        .is_none()));
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(editor_text(&fixture, cx), "original draft");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_clean_document_with_uncertain_durability_keeps_window_close_pending(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    fixture.view.update(cx, |app, _| {
        let document = app.document_pane.document_view.as_mut().unwrap();
        assert!(!document.is_dirty());
        document.durability_uncertain = true;
    });

    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(
        fixture.view.read_with(cx, |app, _| app
            .document_pane
            .pending_document_transition
            .is_some()),
        "the close intent waits for durability retry instead of tearing down"
    );
    fixture.view.update(cx, |app, _| {
        app.document_pane
            .document_view
            .as_mut()
            .unwrap()
            .durability_uncertain = false;
        app.navigation
            .pending
            .insert("pending-terminal".into(), "starting".into());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.interaction.closing);
        assert!(app.document_pane.open_document.is_some());
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn app_quit_asks_before_stopping_pending_terminals_and_cancel_keeps_them(
    cx: &mut TestAppContext,
) {
    let fixture = open_git(cx);
    fixture.view.update(cx, |app, _| {
        app.navigation
            .pending
            .insert("pending-terminal".into(), "starting".into());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_app_quit(window, cx));
    })
    .unwrap();
    assert!(super::confirmation_open(fixture.handle, cx));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window
                .within("dialog")
                .find(("confirmation-choice", 1usize))
                .label(),
            Some("Stop and quit"),
            "the app-quit route keeps its requested final action"
        );
    })
    .unwrap();
    super::answer_confirmation(fixture.handle, "Cancel", cx);
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.pending.contains_key("pending-terminal"));
        assert!(!app.interaction.closing);
    });
    close(&fixture, cx);
}

/// Wait, bounded, for the window's own state to say so.
///
/// The window is gone once the close it asked for has happened, so a wait that
/// drew frames would be waiting for something that has already left: the
/// entity outlives the window, and the wait is on that. The bound is real
/// time, because the work that answers is a real save or a real formatter and
/// a clock that ran ahead of it would say nothing.
fn wait_for_state(
    fixture: &GitFixture,
    cx: &mut TestAppContext,
    within: Duration,
    wanted: impl Fn(&crate::app::TerminalWindow) -> bool,
) -> bool {
    let deadline = std::time::Instant::now() + within;
    loop {
        if fixture.view.read_with(cx, |app, _| wanted(app)) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The labels the open confirmation offers, in the order it offers them.
fn confirmation_labels(fixture: &GitFixture, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        (0..3usize)
            .filter_map(|choice| {
                window
                    .within("dialog")
                    .try_find(("confirmation-choice", choice))
                    .and_then(|button| button.label().map(str::to_owned))
            })
            .collect()
    })
    .unwrap()
}

/// The id of the next session a test opens.
static NEXT_SESSION_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A session with a real program running in front of the shell.
///
/// The shell is interactive, because a shell that is not gives its jobs no
/// process group of their own: the operating system would then name the shell
/// itself as what is in front, and the window would have no way to know that
/// something was working.
fn session_with_foreground(
    backend: &Arc<crate::pty::TerminalBackend>,
) -> crate::terminal::TerminalSession {
    use crate::terminal::{TerminalSession, TerminalSessionConfig};
    let id = format!(
        "muster-test-foreground-{}",
        NEXT_SESSION_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut config = TerminalSessionConfig::new(
        id,
        std::env::temp_dir(),
        INITIAL_COLUMNS,
        INITIAL_ROWS,
        Some(std::path::PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-i".to_owned()]);
    config.status_interval = Duration::from_millis(20);
    config.drain_deadline = Duration::from_millis(500);
    let session =
        TerminalSession::spawn(Arc::clone(backend), config).expect("the test session spawns");
    session
        .resize(INITIAL_COLUMNS, INITIAL_ROWS)
        .expect("the session takes the size it was opened at");
    session
        .send_text("sleep 30\n")
        .expect("the command reaches the shell");
    session
}

/// Wait, bounded, for the session to report a program in front of its shell.
///
/// The answer is the operating system's, read on the session's own cadence, so
/// this waits for it rather than for the shell to have drawn a prompt.
fn wait_for_foreground(session: &crate::terminal::TerminalSession) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if session.status().foreground.running {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Put a real terminal in the window, the way the app wires one.
///
/// The terminal is a real process behind a real PTY: what the window asks
/// about it is the operating system's own answer, not a state a test wrote
/// down.
fn attach_terminal(
    fixture: &GitFixture,
    session: &crate::terminal::TerminalSession,
    cx: &mut TestAppContext,
) {
    let checkout = fixture.checkout.clone();
    cx.update_window(fixture.handle, |_, _window, cx| {
        fixture.view.update(cx, |app, cx| {
            let shell = Arc::new(crate::session_owner::OwnedShell {
                session: session.clone(),
                metrics: Arc::new(std::sync::Mutex::new(crate::session_owner::UNMEASURED_CELL)),
            });
            let view = cx.new(|cx| {
                crate::terminal::TerminalView::new(session.clone(), Arc::clone(&shell.metrics), cx)
            });
            app.terminals_state.terminals.insert(
                "running".to_owned(),
                crate::app::LiveTerminal {
                    checkout_id: checkout.clone(),
                    view,
                    shell,
                },
            );
        });
    })
    .unwrap();
}

/// A program that is working is asked about, through both ways out.
///
/// The window's close and the app's Quit are two answers to one question: may
/// the terminals be stopped? A program in front of the shell is that question,
/// and the answer that says no leaves it working.
#[gpui_kit::test]
fn the_close_and_the_quit_ask_about_a_program_that_is_working(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let backend = Arc::new(crate::pty::TerminalBackend::default());
    let session = session_with_foreground(&backend);
    assert!(
        wait_for_foreground(&session),
        "the session never reported a program in front of its shell"
    );
    attach_terminal(&fixture, &session, cx);

    // The close asks.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        vec!["Cancel".to_owned(), "Stop and close".to_owned()],
        "the close asks before it stops a program that is working"
    );
    answer_confirmation(fixture.handle, "Cancel", cx);
    assert!(
        session.status().foreground.running,
        "the answer that says no leaves the program working"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.interaction.closing,
            "the window the person did not close is open"
        );
    });

    // The quit asks the same question and keeps its own final action.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_app_quit(window, cx));
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        vec!["Cancel".to_owned(), "Stop and quit".to_owned()],
        "the quit asks before it stops a program that is working"
    );
    answer_confirmation(fixture.handle, "Cancel", cx);
    assert!(
        session.status().foreground.running,
        "the answer that says no leaves the program working"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.interaction.closing,
            "the app the person did not quit is running"
        );
    });
    close(&fixture, cx);
    let _ = session.close().wait();
}

/// The document is decided before anything is stopped.
///
/// A draft is somebody's work and a terminal is somebody else's: the question
/// about the draft comes first, because an answer about the terminal cannot
/// answer it.
#[gpui_kit::test]
async fn app_quit_asks_about_the_document_before_the_terminals(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    let backend = Arc::new(crate::pty::TerminalBackend::default());
    let session = session_with_foreground(&backend);
    assert!(
        wait_for_foreground(&session),
        "the session never reported a program in front of its shell"
    );
    attach_terminal(&fixture, &session, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture
            .view
            .update(cx, |app, cx| app.request_app_quit(window, cx));
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        vec!["Cancel".to_owned(), "Save".to_owned(), "Discard".to_owned()],
        "the document is decided before anything is stopped"
    );
    // The draft is discarded, and only then is the program asked about.
    answer_confirmation(fixture.handle, "Discard", cx);
    assert_eq!(
        confirmation_labels(&fixture, cx),
        vec!["Cancel".to_owned(), "Stop and quit".to_owned()],
        "the program is asked about once the document has been decided"
    );
    answer_confirmation(fixture.handle, "Cancel", cx);
    assert!(
        session.status().foreground.running,
        "the answer that says no leaves the program working"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.interaction.closing,
            "the app the person did not quit is running"
        );
    });
    close(&fixture, cx);
    let _ = session.close().wait();
}

#[gpui_kit::test]
async fn clean_in_flight_save_and_format_keep_close_pending_until_idle(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    fixture.view.update(cx, |app, _| {
        app.document_pane.document_view.as_mut().unwrap().saving = true
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(fixture.view.read_with(cx, |app, _| app
        .document_pane
        .pending_document_transition
        .is_some()));

    fixture.view.update(cx, |app, _| {
        let document = app.document_pane.document_view.as_mut().unwrap();
        document.saving = false;
        document.formatting = true;
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    assert!(fixture.view.read_with(cx, |app, _| app
        .document_pane
        .pending_document_transition
        .is_some()));

    fixture.view.update(cx, |app, _| {
        app.document_pane.document_view.as_mut().unwrap().formatting = false;
        app.navigation
            .pending
            .insert("pending-terminal".into(), "starting".into());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Cancel", cx);
    close(&fixture, cx);
}

/// A queued close is carried by the answer of the work it waited for.
///
/// The guard that keeps a clean document from closing is half of the rule: the
/// completion of the work in flight has to reach the queued close, or the
/// window sits there with a close nobody has answered. This one runs the real
/// save — off the UI thread, through the file boundary — and asks for the
/// close while it is still on its way.
#[gpui_kit::test]
async fn a_durability_retry_carries_the_queued_window_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    // The published-but-not-durable state: the bytes are visible, the
    // directory entry was not confirmed, and the text itself is clean.
    fixture.view.update(cx, |app, _| {
        let document = app.document_pane.document_view.as_mut().unwrap();
        assert!(!document.is_dirty());
        document.durability_uncertain = true;
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.pending_document_transition.is_some(),
            "the close waits for the durability instead of tearing down"
        );
        assert!(!app.interaction.closing);
    });
    // The retry is the real save, and its completion is what has to carry the
    // queued close on.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.save_document(window, cx));
    })
    .unwrap();
    // The save is a real write on a real thread, so the wait is the file
    // system's own: ten seconds, the bound the other saves use.
    assert!(
        wait_for_state(&fixture, cx, Duration::from_secs(10), |app| app
            .interaction
            .closing),
        "the queued close continues once the retry has answered"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.pending_document_transition.is_none());
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// The same rule for a save that is still on its way when the close is asked
/// for: the close waits, and the save's own completion carries it on.
#[gpui_kit::test]
async fn a_save_in_flight_carries_the_queued_window_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture.view.update(cx, |app, cx| {
            app.save_document(window, cx);
            app.request_window_close(window, cx);
        });
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.pending_document_transition.is_some(),
            "the close waits for the save instead of tearing down"
        );
        assert!(!app.interaction.closing);
    });
    // The save is a real write on a real thread, so the wait is the file
    // system's own: ten seconds, the bound the other saves use.
    assert!(
        wait_for_state(&fixture, cx, Duration::from_secs(10), |app| app
            .interaction
            .closing),
        "the queued close continues once the save has answered"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original draft",
        "the draft was written before the window went"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.pending_document_transition.is_none());
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// The close's own Save answer still saves and then closes.
///
/// This is the ordinary flow: the draft is saved because the person said so,
/// and the window they asked to close goes on once the write has answered.
#[gpui_kit::test]
async fn the_closes_save_answer_writes_the_draft_and_closes_the_window(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Save", cx);
    // The save is a real write on a real thread, so the wait is the file
    // system's own: ten seconds, the bound the other saves use.
    assert!(
        wait_for_state(&fixture, cx, Duration::from_secs(10), |app| app
            .interaction
            .closing),
        "the window the person closed is closed"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original draft",
        "the draft the person saved is on disk"
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(app.document_pane.pending_document_transition.is_none());
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// The close asks before it stops a terminal, and the approval closes it.
///
/// The last link of the close: the work is done, the terminals are still
/// running, so the close is asked about rather than taken, and the answer
/// that says yes is what ends the window.
#[gpui_kit::test]
async fn the_close_asks_before_stopping_a_terminal_and_the_approval_closes_it(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt;
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    fixture.view.update(cx, |app, _| {
        app.navigation
            .pending
            .insert("pending-terminal".into(), "starting".into());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Save", cx);
    // The save that answers the draft is a real write on a real thread, and the
    // question about the terminal comes after it: ten seconds is the bound the
    // other saves use.
    cx.wait_for(fixture.handle, Duration::from_secs(10), |window, cx| {
        window.has_active_dialog(cx)
    })
    .await;
    assert!(
        confirmation_open(fixture.handle, cx),
        "the close asks about the terminal it would stop"
    );
    fixture
        .view
        .read_with(cx, |app, _| assert!(!app.interaction.closing));
    answer_confirmation(fixture.handle, "Stop and close", cx);
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.interaction.closing,
            "the approved close ends the window"
        );
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// A save that is refused keeps the draft and keeps the queued close.
///
/// The failure is not the end of the close: the draft is still the person's
/// work and the close is still what they asked for, so the window waits for
/// another answer rather than throwing either of them away.
#[gpui_kit::test]
async fn a_refused_save_keeps_the_draft_and_the_queued_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    // The file changes under the save, so the write is refused before it
    // publishes anything.
    std::fs::write(fixture.root.join("first.txt"), "external edit").unwrap();
    answer_confirmation(fixture.handle, "Save", cx);
    cx.run_until_parked();
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .interaction
            .toasts
            .latest_error()
            .map(str::to_owned)),
        Some("file changed on disk; reload it before saving".to_owned())
    );
    fixture.view.read_with(cx, |app, _| {
        assert!(
            !app.interaction.closing,
            "a refused save does not close the window"
        );
        assert!(
            app.document_pane.pending_document_transition.is_some(),
            "the queued close survives the refusal"
        );
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
    });
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(editor_text(&fixture, cx), "original draft");
    })
    .unwrap();
    // The close is still answerable: asking again raises the same question,
    // and the answer is what ends the window.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.request_window_close(window, cx));
    })
    .unwrap();
    assert!(confirmation_open(fixture.handle, cx));
    answer_confirmation(fixture.handle, "Discard", cx);
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.interaction.closing,
            "the close is not deadlocked by the refusal"
        );
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// A formatter of the test's own, and the text it writes.
///
/// The formatter the app runs is the person's own Prettier, found by name on
/// PATH: a test that used it would prove what the machine running the test
/// happens to have installed rather than what the app does with an answer.
/// This one is a script the test writes, so the answer is the same everywhere.
fn fixture_formatter() -> (tempfile::TempDir, std::path::PathBuf, &'static str) {
    use std::os::unix::fs::PermissionsExt;
    const FORMATTED: &str = "const formatted = true;\n";
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("prettier");
    std::fs::write(
        &executable,
        "#!/bin/sh\nprintf 'const formatted = true;\\n'\n",
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    (directory, executable, FORMATTED)
}

/// A format that finishes reaches the queued close as well.
///
/// The format is not leaving the document, so its completion asks the same
/// question a pending destination would; a close waiting behind it is that
/// question's answer, and it is asked rather than dropped.
#[gpui_kit::test]
async fn a_finished_format_carries_the_queued_window_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // The formatter is the test's own, so what the format answers is the same
    // answer everywhere and not the machine's answer to "is Prettier installed".
    let (_directory, formatter, formatted) = fixture_formatter();
    fixture.view.update(cx, |app, _| {
        app.document_pane.formatter_command = Some(formatter)
    });
    std::fs::write(fixture.root.join("first.ts"), "const a = 1;\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.ts".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.ts")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input("const b = 2;", cx);
        fixture.view.update(cx, |app, cx| {
            app.format_document(window, cx);
            app.request_window_close(window, cx);
        });
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.pending_document_transition.is_some(),
            "the close waits for the format instead of tearing down"
        );
        assert!(!app.interaction.closing);
    });
    // The formatter's own deadline is twenty seconds, so the wait is longer
    // than the work it waits for.
    assert!(
        wait_for_state(&fixture, cx, Duration::from_secs(30), |app| !app
            .document_pane
            .document_view
            .as_ref()
            .expect("a document is open")
            .formatting),
        "the format answered"
    );
    // The format answered rather than refused: the editor holds what the
    // formatter wrote, and nothing was said against it.
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(
            app.document_pane
                .document_view
                .as_ref()
                .expect("a document is open")
                .state
                .read(cx)
                .text(),
            formatted,
            "the formatter wrote its answer into the editor"
        );
        assert_eq!(
            app.interaction.toasts.latest_error().map(str::to_owned),
            None,
            "the format succeeded rather than refusing"
        );
    });
    assert!(
        confirmation_open(fixture.handle, cx),
        "the format's completion asks the question the close is waiting for"
    );
    answer_confirmation(fixture.handle, "Discard", cx);
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.interaction.closing,
            "the close the format asked about is answered"
        );
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

/// A format of a document nobody has edited carries the queued close too.
///
/// There is nothing for that format to ask about, so the close that was
/// waiting behind it is the answer, and the window goes on by itself.
#[gpui_kit::test]
async fn a_clean_format_carries_the_queued_window_close(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // The test's own formatter, and a document already in the form it writes,
    // so the format leaves the text as it is and there is nothing to decide.
    let (_directory, formatter, formatted) = fixture_formatter();
    fixture.view.update(cx, |app, _| {
        app.document_pane.formatter_command = Some(formatter)
    });
    std::fs::write(fixture.root.join("first.ts"), formatted).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.ts".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.ts")
    })
    .await;
    fixture.view.update(cx, |app, _| {
        assert!(!app.document_pane.document_view.as_ref().unwrap().is_dirty());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.format_document(window, cx);
            app.request_window_close(window, cx);
        });
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(
            app.document_pane.pending_document_transition.is_some(),
            "the close waits for the format instead of tearing down"
        );
        assert!(!app.interaction.closing);
    });
    // The formatter's own deadline is twenty seconds, so the wait is longer
    // than the work it waits for.
    assert!(
        wait_for_state(&fixture, cx, Duration::from_secs(30), |app| app
            .interaction
            .closing),
        "the queued close continues once the format has answered"
    );
    // The window is gone by now — the close it asked for is what removed it —
    // so what the format answered is read from the window's own state.
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(
            app.document_pane
                .document_view
                .as_ref()
                .expect("a document is open")
                .state
                .read(cx)
                .text(),
            formatted,
            "the formatter answered, and its answer is what the editor holds"
        );
        assert_eq!(
            app.interaction.toasts.latest_error().map(str::to_owned),
            None,
            "the format succeeded rather than refusing"
        );
        assert!(app.document_pane.pending_document_transition.is_none());
    });
    fixture
        .view
        .update(cx, |app, _| app.terminals_state.owner.stop());
}

#[gpui_kit::test]
async fn uncertain_publication_blocks_navigation_until_durability_retry(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    let open = |path: &'static str, cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                app.request_document(repo, checkout, path.into(), window, cx);
            });
        })
        .unwrap();
    };
    open("first.txt", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    fixture.view.update(cx, |app, _| {
        app.document_pane
            .document_view
            .as_mut()
            .unwrap()
            .durability_uncertain = true;
    });
    open("second.txt", cx);
    assert!(!confirmation_open(fixture.handle, cx));
    assert_eq!(
        fixture.view.read_with(cx, |app, _| app
            .document_pane
            .document_target
            .as_ref()
            .unwrap()
            .1
            .clone()),
        "first.txt"
    );
    assert!(draw_until(&fixture, cx, "save-document"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(gpui_kit::ElementId::from("save-document"), cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "second.txt")
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn closing_an_inactive_document_saves_only_that_item(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    let open = |path: &'static str, cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let repo = app.navigation.repos[0].clone();
                let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
                app.request_document(repo, checkout, path.to_owned(), window, cx);
            });
        })
        .unwrap();
    };
    open("first.txt", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" saved", cx);
    })
    .unwrap();
    open("second.txt", cx);
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "close-view-first.txt"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("close-view-first.txt", cx)
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Save", cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.drafts.is_empty()
    })
    .await;
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, file)| file.path() == "second.txt")
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout],
            "second.txt"
        );
    });
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("first.txt")).unwrap(),
        "original saved"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn navigation_requested_while_saving_parks_newer_edits(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" first edit", cx);
        fixture.view.update(cx, |app, _| {
            app.document_pane.document_view.as_mut().unwrap().saving = true
        });
        window.input(" newer edit", cx);
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "second.txt".into(), window, cx);
        });
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    fixture.view.update(cx, |app, _| {
        app.document_pane.document_view.as_mut().unwrap().saving = false
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    open(cx, &fixture, "first.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "original first edit newer edit");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn navigation_requested_during_formatting_is_deferred_until_idle(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    std::fs::write(fixture.root.join("second.txt"), "destination").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        fixture.view.update(cx, |app, _| {
            app.document_pane.document_view.as_mut().unwrap().formatting = true
        });
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "second.txt".into(), window, cx);
        });
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    fixture.view.update(cx, |app, _| {
        app.document_pane.document_view.as_mut().unwrap().formatting = false
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    open(cx, &fixture, "first.txt").await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), "original draft");
    })
    .unwrap();
    close(&fixture, cx);
}

/// A draft with nowhere to go is not a decision anybody has to make.
///
/// The helper is also how a format finishes, and a format navigates nowhere, so
/// without a pending destination it has nothing to apply and nothing to ask
/// about: the draft stays exactly where the person left it.
#[gpui_kit::test]
async fn a_document_transition_with_no_destination_asks_nothing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.txt".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.txt")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture.view.update(cx, |app, _| {
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
        assert!(app.document_pane.pending_document_transition.is_none());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.continue_document_transition(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!confirmation_open(fixture.handle, cx));
    fixture.view.update(cx, |app, _| {
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
        assert!(app.document_pane.pending_document_transition.is_none());
        assert_eq!(
            app.document_pane.document_target.as_ref().unwrap().1,
            "first.txt"
        );
    });
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(editor_text(&fixture, cx), "original draft");
    })
    .unwrap();
    close(&fixture, cx);
}

/// Finishing a format is not leaving the document, however the format went.
///
/// Whether the formatter installed its text or refused to run, its completion
/// asks the same helper a pending navigation would, and a draft nobody was
/// navigating away from has to survive that without a prompt. The answer does
/// not depend on whether a Prettier happens to be installed, so the check is
/// the decision rather than the formatter's own outcome.
#[gpui_kit::test]
async fn a_finished_format_with_no_destination_asks_nothing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("first.ts"), "const a = 1;\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "first.ts".into(), window, cx);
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
            .is_some_and(|(_, file)| file.path() == "first.ts")
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        click_editor(&fixture, window, cx);
        window.input("const b = 2;", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |app, cx| app.format_document(window, cx));
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(30), |_, cx| {
        !fixture
            .view
            .read(cx)
            .document_pane
            .document_view
            .as_ref()
            .expect("a document is open")
            .formatting
    })
    .await;
    assert!(!confirmation_open(fixture.handle, cx));
    fixture.view.update(cx, |app, _| {
        assert!(app.document_pane.document_view.as_ref().unwrap().is_dirty());
        assert!(app.document_pane.pending_document_transition.is_none());
        assert_eq!(
            app.document_pane.document_target.as_ref().unwrap().1,
            "first.ts"
        );
    });
    close(&fixture, cx);
}

/// Put the caret in the open document's editor, which is where a person types.
fn click_editor(fixture: &GitFixture, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    let state = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .expect("a document is open")
            .state
            .clone()
    });
    window.click(("input", state.entity_id()), cx);
}

/// The text the open document's editor holds.
fn editor_text(fixture: &GitFixture, cx: &gpui_kit::App) -> String {
    fixture.view.read_with(cx, |app, cx| {
        app.document_pane
            .document_view
            .as_ref()
            .expect("a document is open")
            .state
            .read(cx)
            .text()
            .to_string()
    })
}

/// A picture read for a document that has been closed updates nothing and keeps
/// nothing.
///
/// The store a read publishes into belongs to the document that named the
/// picture, so a read that lands after the document is gone has nowhere to put
/// its bytes and nothing to retain: the store went with the view.
#[gpui_kit::test]
async fn a_picture_read_after_its_document_is_closed_is_dropped(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    let source = "![The diagram](diagram.png)\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;
    let picture = format!("document-media-{}", source.find("![The diagram]").unwrap());
    // One frame: the document is parsed and its picture is on a worker that has
    // not run, which is the window in which this read can go wrong.
    let store = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            fixture.view.read_with(cx, |app, _| {
                app.document_pane
                    .document_view
                    .as_ref()
                    .expect("a document")
                    .media
                    .clone()
            })
        })
        .unwrap();
    let gone = Arc::downgrade(&store);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(gpui_kit::ElementId::from("close-document"), cx);
    })
    .unwrap();
    drop(store);
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    assert!(
        gone.upgrade().is_none(),
        "the prepared pictures and the store that held them went with the document"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(picture.clone()).is_none(),
            "nothing of a closed document is left on screen"
        );
        assert!(
            fixture
                .view
                .read_with(cx, |app, _| app.document_pane.document_view.is_none()),
            "and the document pane is closed rather than showing a late arrival"
        );
    })
    .unwrap();

    // Opening it again reads it again into a store of its own: the late read
    // above published nothing that this document could have drawn.
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;
    assert!(
        draw_until(&fixture, cx, &picture),
        "the reopened document reads its picture afresh"
    );
    assert!(
        fixture.view.read_with(cx, |app, _| {
            app.document_pane
                .document_view
                .as_ref()
                .is_some_and(|view| view.media.image("diagram.png").is_some())
        }),
        "into a store that belongs to this document alone"
    );
    close(&fixture, cx);
}

/// A picture whose bytes do not decode is said in words rather than left as the
/// blank box a loader that failed always was.
///
/// This is the one failure the bytes can still fail at after the read has
/// succeeded and the format has been decided: the header says PNG and the rest
/// is not one. The picture has arrived, so the node is claimed, and the element
/// that cannot paint falls back to the line that stands in for a picture.
#[gpui_kit::test]
async fn a_picture_that_does_not_decode_is_said_in_words(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    // A real PNG header, and then nothing that is an image.
    let mut broken = ONE_PIXEL_PNG[..8].to_vec();
    broken.extend_from_slice(b"not the rest of a picture");
    std::fs::write(fixture.root.join("broken.png"), &broken).unwrap();
    std::fs::write(fixture.root.join("diagram.png"), ONE_PIXEL_PNG).unwrap();
    let source = "![The broken one](broken.png)\n\n![The good one](diagram.png)\n";
    std::fs::write(fixture.root.join("README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "README.md")
    })
    .await;
    let id = |said: &str| {
        format!(
            "document-media-{}",
            source.find(&format!("![{said}]")).unwrap()
        )
    };
    let said_id = |said: &str| {
        format!(
            "document-media-said-{}",
            source.find(&format!("![{said}]")).unwrap()
        )
    };
    assert!(
        draw_until(&fixture, cx, &id("The good one")),
        "the picture that does decode is drawn"
    );

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(said_id("The broken one")).is_some(),
            "a picture that will not decode is said in words where it was going to be"
        );
        assert!(
            window.try_find(said_id("The good one")).is_none(),
            "a picture that decoded is a picture, and says nothing in its place"
        );
    })
    .unwrap();
    let words = reading(&fixture, cx);
    assert!(
        words.contains("The broken one") && words.contains("The good one"),
        "and both are still what a selection of the reading copies: {words}"
    );
    close(&fixture, cx);
}

/// What is drawn is the bytes that were read.
///
/// A picture that is prepared is not read again: the name it was read from can
/// be gone, or can be pointing at something else entirely, and the reading keeps
/// the copy it took. That is the whole difference between handing the toolkit
/// bytes and handing it a path it will reopen whenever it likes.
///
/// The document is a nested one reaching a sibling directory, which is the name
/// a README most often spells: `../` walked, still inside the checkout.
#[gpui_kit::test]
async fn a_picture_drawn_is_the_bytes_that_were_read(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::create_dir_all(fixture.root.join("docs/guide")).unwrap();
    std::fs::create_dir_all(fixture.root.join("docs/assets")).unwrap();
    std::fs::write(fixture.root.join("docs/assets/diagram.png"), ONE_PIXEL_PNG).unwrap();
    let source = "![The diagram](../assets/diagram.png)\n";
    std::fs::write(fixture.root.join("docs/guide/README.md"), source).unwrap();
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "docs/guide/README.md".into(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .document_pane
            .open_document
            .as_ref()
            .is_some_and(|(_, preview)| preview.path() == "docs/guide/README.md")
    })
    .await;
    let picture = format!("document-media-{}", source.find("![The diagram]").unwrap());
    assert!(draw_until(&fixture, cx, &picture));
    let prepared = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.media.image("docs/assets/diagram.png"))
            .expect("the worker read the picture this nested document names")
    });

    // The name now leads somewhere else, and would be a picture the reader never
    // asked for if anything reopened it.
    std::fs::write(
        fixture.root.join("docs/assets/diagram.png"),
        b"not a picture any more\n",
    )
    .unwrap();
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    let again = fixture.view.read_with(cx, |app, _| {
        app.document_pane
            .document_view
            .as_ref()
            .and_then(|view| view.media.image("docs/assets/diagram.png"))
    });
    assert!(
        again
            .as_ref()
            .is_some_and(|again| Arc::ptr_eq(again, &prepared)),
        "the picture is the one that was read, kept as it was read"
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(picture.clone()).is_some(),
            "and it is still drawn after the file behind its name changed"
        );
        let decoded = prepared
            .get_render_image(window, cx)
            .expect("the toolkit decoded the bytes the read brought back");
        assert_eq!(
            decoded.as_bytes(0).map(<[u8]>::len),
            Some(4),
            "the pixel is the one that was read"
        );
    })
    .unwrap();
    close(&fixture, cx);
}

fn modified_click(window: &mut Window, id: &str, modifiers: gpui_kit::Modifiers, cx: &mut App) {
    use gpui_kit::{InputEvent, MouseButton, MouseDownEvent, MouseUpEvent};
    let position = window.find(id.to_owned()).bounds().center();
    pointer_move(window, position, None, cx);
    window.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

#[gpui_kit::test]
async fn preview_slots_replace_independently_until_pinned(cx: &mut TestAppContext) {
    use crate::app::{ViewKind, ViewPin};
    let fixture = open_git(cx);
    for path in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        std::fs::write(fixture.root.join(path), format!("{path}\n").repeat(90)).unwrap();
    }
    let pin = |kind, path: &str| ViewPin {
        checkout_id: fixture.checkout.clone(),
        kind,
        path: Some(path.into()),
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.inspector_tab = InspectorTab::Files;
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_directory(repo, checkout, String::new(), window, cx);
            app.request_git_status(&fixture.checkout, cx);
        });
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "file-control:a.txt"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("file-control:a.txt", cx)
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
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
            .clone();
        click_editor(&fixture, window, cx);
        window.press("shift-right", cx);
        window.press("secondary-c", cx);
        window.scroll(
            ("input", editor.entity_id()),
            gpui_kit::ScrollDelta::Lines(point(0., -6.)),
            cx,
        );
        window.render_frame(cx);
        assert!(fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Preview, "a.txt")));
        assert!(window
            .find("select-view-a.txt")
            .label()
            .unwrap()
            .contains("Double-click"));
        window.click("file-control:b.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("select-view-a.txt").is_none());
        assert!(window.find("select-view-b.txt").visible());
        assert!(fixture.view.read(cx).document_pane.parked.is_empty());
        fixture.view.update(cx, |app, cx| {
            app.files_panel.inspector_tab = InspectorTab::Changes;
            cx.notify();
        });
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "change-control-a.txt"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("change-control-a.txt", cx)
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-patch"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("change-control-b.txt", cx);
        window.render_frame(cx);
        assert!(window.try_find("select-view-diff:a.txt").is_none());
        assert!(window.find("select-view-b.txt").visible());
        assert!(window.find("select-view-diff:b.txt").visible());
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-patch"));
    cx.update_window(fixture.handle, |_, window, cx| {
        let nav = &fixture.view.read(cx).navigation;
        assert!(nav.is_preview(&pin(ViewKind::Diff, "b.txt")));
        assert!(nav.is_preview(&pin(ViewKind::Preview, "b.txt")));
        window.click(("review-new", 2usize), cx);
        window.render_frame(cx);
        assert!(!fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Diff, "b.txt")));
        window.input("Look here", cx);
        window.click("change-control-c.txt", cx);
        window.render_frame(cx);
        assert!(window.find("select-view-diff:b.txt").visible());
        assert!(window.find("select-view-diff:c.txt").visible());
        window.double_click("select-view-b.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(!fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Preview, "b.txt")));
        fixture.view.update(cx, |app, cx| {
            app.files_panel.inspector_tab = InspectorTab::Files;
            cx.notify();
        });
        window.render_frame(cx);
        window.double_click("file-control:c.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(!fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Preview, "c.txt")));
        window.click("file-control:d.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Preview, "d.txt")));
        click_editor(&fixture, window, cx);
        window.input("edited", cx);
        window.render_frame(cx);
        assert!(!fixture
            .view
            .read(cx)
            .navigation
            .is_preview(&pin(ViewKind::Preview, "d.txt")));
        window.click("file-control:a.txt", cx);
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("select-item-d.txt (edited)").visible());
        for name in ["a", "b", "c"] {
            assert!(window.find(format!("select-view-{name}.txt")).visible());
        }
        let nav = &fixture.view.read(cx).navigation;
        assert_eq!(nav.views_in(&fixture.checkout).count(), 6);
        assert!(nav.is_preview(&pin(ViewKind::Preview, "a.txt")));
        assert!(nav.is_preview(&pin(ViewKind::Diff, "c.txt")));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn path_actions_keep_modified_clicks_in_muster_and_copy_without_navigating(
    cx: &mut TestAppContext,
) {
    use gpui_kit::Modifiers;
    let fixture = open_git(cx);
    let path = "draft notes.txt";
    std::fs::write(fixture.root.join(path), "test\n").unwrap();
    let absolute = fixture.view.read_with(cx, |app, _| {
        std::path::Path::new(&app.navigation.checkout(&fixture.checkout).unwrap().path)
            .join(path)
            .display()
            .to_string()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.inspector_tab = InspectorTab::Files;
            let (repo, checkout) = app.document_source(&fixture.checkout).unwrap();
            app.request_directory(repo, checkout, String::new(), window, cx);
            app.request_git_status(&fixture.checkout, cx);
        });
    })
    .unwrap();
    let file = "file-control:draft notes.txt";
    let change = "change-control-draft notes.txt";
    assert!(draw_until(&fixture, cx, file));
    for (target, expected, index) in [(file, path, 0usize), (change, absolute.as_str(), 1)] {
        if index == 1 {
            fixture.view.update(cx, |app, cx| {
                app.files_panel.inspector_tab = InspectorTab::Changes;
                cx.notify();
            });
            assert!(draw_until(&fixture, cx, change));
        }
        cx.update_window(fixture.handle, |_, window, cx| {
            window.right_click(target, cx)
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let menu = window.within("items");
            assert_eq!(menu.find(0usize).label(), Some("Copy relative path"));
            assert_eq!(menu.find(1usize).label(), Some("Copy absolute path"));
            assert_eq!(menu.find(3usize).label(), Some("Open externally"));
            window.within("items").click(index, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(expected)
            );
            assert_eq!(
                fixture
                    .view
                    .read(cx)
                    .navigation
                    .views_in(&fixture.checkout)
                    .count(),
                index
            );
            modified_click(
                window,
                target,
                Modifiers {
                    platform: true,
                    ..Default::default()
                },
                cx,
            );
        })
        .unwrap();
        let opened = if index == 0 {
            "copy-document-path"
        } else {
            "copy-diff-path"
        };
        assert!(draw_until(&fixture, cx, opened));
        cx.update_window(fixture.handle, |_, window, cx| {
            modified_click(
                window,
                target,
                Modifiers {
                    control: true,
                    ..Default::default()
                },
                cx,
            );
            let nav = &fixture.view.read(cx).navigation;
            assert_eq!(nav.views_in(&fixture.checkout).count(), index + 1);
            assert!(nav
                .views_in(&fixture.checkout)
                .all(|(_, pin)| !nav.is_preview(pin)));
        })
        .unwrap();
        assert!(draw_until(&fixture, cx, opened));
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.find("select-view-draft notes.txt").visible());
        assert_eq!(
            window.find("select-view-diff:draft notes.txt").selected(),
            Some(true)
        );
        window.right_click(change, cx);
    })
    .unwrap();
    cx.run_until_parked();
    // Simulate the file vanishing between menu open and activation.
    // The validated opener must refuse it before invoking a system application.
    std::fs::remove_file(fixture.root.join(path)).unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.within("items").click(3usize, cx);
    })
    .unwrap();
    let key = (fixture.checkout.clone(), path.to_string());
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .external_notices
            .contains_key(&key)
    })
    .await;
    assert!(draw_until(&fixture, cx, "dismiss-external-draft notes.txt"));
    close(&fixture, cx);
}

/// A name too long for the panel is reachable, not shortened.
///
/// Legacy's rows are `max-content` and the panel scrolls sideways; the native one
/// truncated at the panel's edge, so a deep tree's tail was unreadable with no
/// way to see it. The scrollbar is not asserted as pixels: what is asserted is the
/// handle's own maximum offset, which is the number the layout derived from the
/// widest row.
#[gpui_kit::test]
async fn a_name_too_long_for_the_panel_is_scrolled_to_not_cut(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let long = "a-widget-with-a-really-long-file-name-that-does-not-fit-inside-the-panel.tsx";
    std::fs::write(fixture.root.join(long), "x").unwrap();
    let key = |path: &str| (fixture.checkout.clone(), path.to_owned());
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.navigation.active_checkout = Some(fixture.checkout.clone());
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&key(""))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == long))
    })
    .await;

    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let scroll = fixture.view.read(cx).frame.files_scroll.clone();
        let name = window.find(format!("file-name-{long}")).bounds();
        let slot = window.find(format!("file-slot-{long}")).bounds();
        assert!(
            scroll.max_offset().x > px(0.),
            "a name wider than the panel is reachable sideways: max {:?}",
            scroll.max_offset().x
        );
        assert_eq!(
            slot.origin.x
                - window
                    .find(format!("file-control:{long}"))
                    .bounds()
                    .origin
                    .x,
            px(8.),
            "and the row still starts at the panel's own gutter"
        );
        assert!(
            name.size.width > px(200.),
            "the name is drawn whole rather than shortened to fit"
        );
    })
    .unwrap();

    // A tree whose names all fit scrolls nowhere: the width is the panel's.
    std::fs::remove_file(fixture.root.join(long)).unwrap();
    std::fs::write(fixture.root.join("short.txt"), "x").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.file_entries.remove(&key(""));
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_directory(repo, checkout, String::new(), window, cx);
        })
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .file_entries
            .get(&key(""))
            .is_some_and(|entries| entries.iter().any(|entry| entry.path == "short.txt"))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let scroll = fixture.view.read(cx).frame.files_scroll.clone();
        assert_eq!(
            scroll.max_offset().x,
            px(0.),
            "a tree that fits does not scroll sideways"
        );
        let row = window.find("file-control:short.txt").bounds();
        assert_eq!(row.size.width, px(279.), "and its row fills the panel");
    })
    .unwrap();
    close(&fixture, cx);
}

/// The change set is read in a panel that does not scroll sideways.
///
/// Legacy's rows are `max-content` and the panel scrolled to follow a long path,
/// so the Git letter and the counts scrolled off with it and the name was only
/// readable by scrolling after it. A row is the panel's width now: the letter
/// and the counts keep their columns, and the name takes what is left of the row
/// and ends in an ellipsis.
#[gpui_kit::test]
async fn a_change_row_fits_the_panel_and_a_long_name_gives_up_its_room(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let long = "src/components/a-widget-with-a-really-long-file-name-here.tsx";
    std::fs::create_dir_all(fixture.root.join("src/components")).unwrap();
    std::fs::write(fixture.root.join(long), "first\n").unwrap();
    std::fs::write(fixture.root.join("short.txt"), "first\n").unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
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
        "add files",
    ]);
    std::fs::write(fixture.root.join(long), "second\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.request_git_status(&fixture.checkout, cx);
        cx.notify();
    });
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
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        // The rows are the panel's width and no wider, so nothing in the panel
        // is reachable by scrolling sideways.
        let panel = window.find("all-changes").bounds();
        let group = window.find("change-group-src/components").bounds();
        let row = window.find(format!("change-control-{long}")).bounds();
        assert!(
            row.right() <= panel.right(),
            "a row is the panel's width: {row:?} runs past {panel:?}"
        );
        assert_eq!(
            group.size.width, row.size.width,
            "and the heading above it is that width too"
        );
        let status = window.find(format!("row-{long}-status")).bounds();
        let name = window.find(format!("change-name-{long}")).bounds();
        let addition = window.find(format!("row-{long}-add")).bounds();
        assert!(
            status.right() <= name.origin.x,
            "the letter keeps its column"
        );
        assert!(name.right() <= addition.origin.x, "the counts keep theirs");
        assert!(
            addition.right() <= row.right(),
            "and the counts are inside the panel: {:?}",
            addition.right() - row.right()
        );
        assert!(
            name.size.width < px(200.),
            "a name too long for the panel is shortened to fit it: {:?}",
            name.size.width
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// A link the opener will refuse, in a document the fixture has actually read.
///
/// `file:` is refused by the opener's own scheme check before anything is
/// spawned, so the whole path is exercised and no browser is ever launched.
const REFUSED_LINK: &str = "file:///etc/passwd";

/// A document whose only content is one link the opener refuses.
fn write_a_refused_link(root: &Path) {
    std::fs::write(
        root.join("README.md"),
        format!("# Links\n\n[not a page]({REFUSED_LINK})\n"),
    )
    .unwrap();
}

/// The window's own work, run with no frame drawn.
///
/// A link used to be left in a queue that only the document pane drained while
/// rendering, so an error that arrives only once something else draws is
/// precisely what this pins. Nothing below renders a frame.
async fn until_the_failure_is_stated(
    cx: &mut TestAppContext,
    view: &Entity<TerminalWindow>,
) -> bool {
    for _ in 0..200 {
        if view.read_with(cx, |app, _| app.interaction.toasts.latest_error().is_some()) {
            return true;
        }
        cx.background_executor.timer(Duration::from_millis(5)).await;
        cx.run_until_parked();
    }
    view.read_with(cx, |app, _| app.interaction.toasts.latest_error().is_some())
}

/// A rendered link the opener refuses is said in the window, and dismissed.
///
/// The notice used to be filed under the file tree's opener key, and the only
/// renderer of that key drew file rows and skipped links, so a link that would
/// not open said nothing at all: a click that looked like it had opened a page.
/// It is the window's toast now, which is drawn whatever the inspector is
/// showing, and this reads it off the screen.
#[gpui_kit::test]
async fn a_refused_link_is_said_in_the_window_and_dismissed(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    write_a_refused_link(&fixture.root);
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();

    // The click itself. Nothing renders between it and the error: a link that
    // waited for a later frame to be opened was a link that opened whenever the
    // window happened to draw next, which is the defect this pins.
    let clicked = cx.update_window(fixture.handle, |_, window, cx| {
        window.click_at("document-markdown", point(px(30.), px(60.)), cx)
    });
    clicked.expect("a click in an open window");
    assert!(
        until_the_failure_is_stated(cx, &fixture.view).await,
        "the click opened the link without anything else having to draw"
    );

    // The error is on screen, in this window's own toast stack.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("toast-stack").is_some(),
            "what the opener refused is said in the window's toast stack"
        );
        fixture.view.read_with(cx, |app, _| {
            assert_eq!(
                app.interaction.toasts.latest_error(),
                Some("only an http or https link can be opened in the browser"),
                "the refusal is the opener's own words"
            );
        });
    })
    .unwrap();

    // A link is a document's, not the tree's: saying so opened nothing else.
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.document_pane
                .document_target
                .as_ref()
                .map(|(_, path)| path.as_str()),
            Some("README.md"),
            "the document that was being read is still the one on screen"
        );
        assert!(app.document_pane.open_document.is_some());
        assert!(app.files_panel.external_notices.is_empty());
        assert!(app.files_panel.expanded_files.is_empty());
        assert_eq!(
            app.files_panel.selected_file[&fixture.checkout], "README.md",
            "a refused link does not move selection away from the open document"
        );
    });

    // And it goes away with its own dismiss button.
    let toast_id = fixture
        .view
        .read_with(cx, |app, _| app.interaction.toasts.newest_id())
        .expect("the toast has an id");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(format!("dismiss-toast-{toast_id}"), cx);
        window.render_frame(cx);
        assert!(
            window.try_find("toast-stack").is_none(),
            "dismissing takes the message away"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.interaction.toasts.latest_error().is_none());
        assert!(
            app.document_pane.open_document.is_some(),
            "and the document is still open"
        );
    });
    close(&fixture, cx);
}

/// The same refusal is said with Files not selected, because the pane it was
/// clicked in is not the inspector.
///
/// Two of the three states the inspector can be in are checked here: the tab
/// set to Changes, and the panels hidden altogether. Neither is where a
/// document is read, and neither may swallow what the opener said.
#[gpui_kit::test]
async fn a_refused_link_is_said_whatever_the_inspector_is_showing(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    write_a_refused_link(&fixture.root);
    fixture.view.update(cx, |app, _| {
        app.navigation.active_checkout = Some(fixture.checkout.clone());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "README.md".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;

    for panels_visible in [true, false] {
        fixture.view.update(cx, |app, cx| {
            app.files_panel.inspector_tab = InspectorTab::Changes;
            app.navigation.panels_visible = panels_visible;
            cx.notify();
        });
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.click_at("document-markdown", point(px(30.), px(60.)), cx);
        })
        .unwrap();
        assert!(
            until_the_failure_is_stated(cx, &fixture.view).await,
            "a link is refused the same way with panels_visible={panels_visible}"
        );
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("toast-stack").is_some(),
                "the toast is the window's, not the inspector's"
            );
        })
        .unwrap();
        let toast_id = fixture
            .view
            .read_with(cx, |app, _| app.interaction.toasts.newest_id())
            .expect("the toast has an id");
        cx.update_window(fixture.handle, |_, window, cx| {
            window.click(format!("dismiss-toast-{toast_id}"), cx);
            window.render_frame(cx);
        })
        .unwrap();
    }
    close(&fixture, cx);
}

/// A link clicked after its window is gone opens nothing, and says nothing.
///
/// The handler holds the window weakly, which is what lets the toolkit's
/// `Send + Sync` callback carry it. The other half of that is what a click does
/// once the window is released: the upgrade fails, the click ends, and nothing
/// is spawned and nothing panics on the way.
#[gpui_kit::test]
async fn a_link_clicked_after_its_window_is_released_opens_nothing(cx: &mut TestAppContext) {
    use gpui_kit::{
        ClickEvent, Modifiers, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent,
    };

    let fixture = open_git(cx);
    let released = fixture.view.downgrade();
    close(&fixture, cx);
    drop(fixture);
    assert!(
        !released.is_upgradable(),
        "the window is gone, which is the state this case is about"
    );

    // A window that has nothing in it, so the handler can be called with the
    // `Window` and `App` the text view would have handed it.
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            crate::app::window_bounds(WindowGeometry::default(), cx),
            cx,
            |_, cx| cx.new(|_| Empty),
        )
    });
    let (handle, _) = crate::test_window::finish(cx, task).expect("a window to click in");
    let click = ClickEvent::Mouse(MouseClickEvent {
        down: MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(0.), px(0.)),
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        },
        up: MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(0.), px(0.)),
            modifiers: Modifiers::none(),
            click_count: 1,
        },
    });
    let handler = crate::document::link_handler(released.clone());
    // Reaching a released window is the failure this pins: the handler answers
    // `Err` and stops, rather than upgrading, spawning an opener, or panicking.
    cx.update_window(handle, |_, window, cx| {
        handler(
            &gpui_kit::SharedString::from(REFUSED_LINK),
            &click,
            window,
            cx,
        );
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!released.is_upgradable());
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_review_note_with_a_missing_line_stays_visible_on_its_file(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let path = "orphan.txt";
    std::fs::write(fixture.root.join(path), "original line\n").unwrap();
    commit_all(&fixture.root, "add review target");
    std::fs::remove_file(fixture.root.join(path)).unwrap();
    let note = muster_core::review::ReviewNote {
        id: "orphan-note".into(),
        checkout_id: fixture.checkout.clone(),
        path: path.into(),
        side: muster_core::review::ReviewSide::Old,
        line_start: 99,
        line_end: None,
        content: "This line disappeared".into(),
        code: "original line".into(),
        code_hash: muster_core::review::review_anchor_hash("original line"),
        outdated: false,
    };
    fixture.view.update(cx, |app, cx| {
        app.review
            .notes
            .insert(fixture.checkout.clone(), vec![note]);
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.open_changes(&fixture.checkout, Some(path.into()), cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .get(&(fixture.checkout.clone(), path.into()))
            .is_some_and(|diff| !diff.patch.is_empty())
    })
    .await;
    assert!(draw_until(&fixture, cx, "review-destination"));
    assert!(draw_until(&fixture, cx, "review-card-orphan-note"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("edit-review-orphan-note", cx);
        window.render_frame(cx);
        assert!(window.find("review-composer-card").visible());
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        assert_eq!(window.find("review-start-up").disabled(), Some(true));
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("review-start-up").is_none());
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        draft.input.clone().update(cx, |input, cx| {
            input.set_value("Keep the excerpt", window, cx)
        });
        window.render_frame(cx);
        window.click("save-review-note", cx);
        let note = &fixture.view.read(cx).review.notes[&fixture.checkout][0];
        assert_eq!(note.content, "Keep the excerpt".into());
        assert_eq!(note.code, "original line");
        assert_eq!(note.line_start, 99);
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn worktree_removal_respects_a_folded_review_and_releases_the_slot_after_cancel(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    let (linked, root) = add_worktree(&fixture, cx);
    let path = "review.txt";
    std::fs::write(root.join(path), "linked\n").unwrap();
    std::fs::write(fixture.root.join(path), "primary\n").unwrap();
    let load = |checkout: &str, cx: &mut TestAppContext| {
        fixture.view.update(cx, |app, cx| {
            assert!(app.navigation.select_checkout(checkout));
            app.open_changes(checkout, Some(path.into()), cx);
        });
        assert!(draw_until(&fixture, cx, "review-patch"));
    };
    load(&linked, cx);
    let range = DiffLineRange::new(path, DiffSide::Modified, 1, 1);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let check = super::removal_attempt(app, &fixture.repo_id, &linked, cx);
            app.begin_review_note(&range, window, cx);
            assert!(app.review.composer.is_none(), "late gesture during removal");
            app.worktree_removal_error(check.request_id, "cancelled".into(), cx);
            app.begin_review_note(&range, window, cx);
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| {
                input.set_value("Do not lose this", window, cx)
            });
            app.collapse_review_note(window, cx);
            app.close_diff();
        });
    })
    .unwrap();
    load(&fixture.checkout, cx);
    fixture.view.update(cx, |app, cx| {
        let request = app.dialogs.worktree_removal.as_ref().unwrap().request_id;
        assert!(app.reserve_worktree_removal(&linked, request, cx).is_none());
        assert!(app
            .dialogs
            .worktree_removal
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("review draft"));
        app.dialogs.worktree_removal = None;
        assert!(app.review.composer.as_ref().unwrap().collapsed);
        assert_eq!(
            app.review
                .composer
                .as_ref()
                .unwrap()
                .input
                .read(cx)
                .value()
                .as_str(),
            "Do not lose this"
        );
    });
    load(&linked, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        window.click("cancel-review-note", cx);
        fixture.view.update(cx, |app, cx| {
            let check = super::removal_attempt(app, &fixture.repo_id, &linked, cx);
            app.archive_worktree(check, cx);
            assert!(app.navigation.archived.contains(&linked));
            assert!(app.review.composer.is_none());
        });
    })
    .unwrap();
    load(&fixture.checkout, cx);
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(&range, window, cx);
            assert_eq!(
                app.review.composer.as_ref().unwrap().checkout_id,
                fixture.checkout
            );
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn hiding_a_missing_worktree_requires_consent_for_its_review_draft(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let (linked, root) = add_worktree(&fixture, cx);
    std::fs::write(root.join("review.txt"), "one\ntwo\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        assert!(app.navigation.select_checkout(&linked));
        app.open_changes(&linked, Some("review.txt".into()), cx);
    });
    assert!(draw_until(&fixture, cx, "review-patch"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(("review-new", 1usize), cx);
        window.render_frame(cx);
        window.input("Still writing", cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.find("resume-review-note").visible());
        fixture.view.update(cx, |app, cx| {
            app.close_diff();
            let checkout = app
                .navigation
                .repos
                .iter_mut()
                .flat_map(|repo| &mut repo.checkouts)
                .find(|item| item.id == linked)
                .unwrap();
            checkout.is_missing = true;
            assert!(app.navigation.select_checkout(&fixture.checkout));
            app.request_dismiss_missing_checkout(&linked, window, cx);
        });
    })
    .unwrap();
    assert_eq!(
        confirmation_labels(&fixture, cx),
        ["Cancel", "Discard draft and remove"]
    );
    answer_confirmation(fixture.handle, "Cancel", cx);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            assert_eq!(
                app.review
                    .draft_in(&linked)
                    .unwrap()
                    .input
                    .read(cx)
                    .value()
                    .as_str(),
                "Still writing"
            );
            assert!(!app.navigation.archived.contains(&linked));
            app.request_dismiss_missing_checkout(&linked, window, cx);
        });
    })
    .unwrap();
    answer_confirmation(fixture.handle, "Discard draft and remove", cx);
    cx.run_until_parked();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.navigation.archived.contains(&linked));
        assert!(app.review.composer.is_none());
    });
    assert_eq!(
        std::fs::read_to_string(root.join("review.txt")).unwrap(),
        "one\ntwo\n"
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn a_changed_second_line_blocks_suggestions_but_not_prose(cx: &mut TestAppContext) {
    use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};
    let fixture = open_lane(cx, "one\nnew\nthree\n", false).await;
    fixture.view.update(cx, |app, cx| {
        let note = ReviewNote {
            checkout_id: fixture.checkout.clone(),
            path: "change.txt".into(),
            side: ReviewSide::New,
            id: "drift".into(),
            line_start: 1,
            line_end: Some(2),
            content: "Check".into(),
            code: "one\nold".into(),
            code_hash: review_anchor_hash("one\nold"),
            outdated: false,
        };
        let short = ReviewNote {
            id: "short".into(),
            line_end: None,
            code: "one".into(),
            code_hash: review_anchor_hash("one"),
            ..note.clone()
        };
        app.review
            .notes
            .insert(fixture.checkout.clone(), vec![note, short]);
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let notes = &fixture.view.read(cx).review.notes[&fixture.checkout];
        assert!(notes[0].outdated);
        assert!(!notes[1].outdated);
        fixture.view.update(cx, |app, cx| {
            app.edit_review_note("drift", window, cx);
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("", window, cx));
            app.suggest_review_changes(window, cx);
            assert!(!app.review.composer.as_ref().unwrap().suggestion);
            assert!(input.read(cx).value().is_empty());
            input.update(cx, |input, cx| input.set_value("Keep prose", window, cx));
            app.save_review_note(cx);
            let note = &app.review.notes[&fixture.checkout][0];
            assert!(note.outdated);
            assert_eq!(note.code, "one\nold");
            assert_eq!(note.content.as_str(), "Keep prose");
            app.accept_outdated_note(&fixture.checkout, "drift", cx);
            let note = &app.review.notes[&fixture.checkout][0];
            assert_eq!(note.code, "one\nnew");
            assert_eq!(note.code_hash, review_anchor_hash("one\nnew"));
            assert!(!note.outdated);
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn resize_keeps_typed_text_even_when_it_matches_an_intermediate_range(
    cx: &mut TestAppContext,
) {
    use crate::review::range::Edge;
    let fixture = open_lane(cx, "one\ntwo\nthree\n", false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(("review-new", 1usize), cx);
        window.render_frame(cx);
        window.click("review-insert-suggestion", cx);
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| input.set_value("one\ntwo", window, cx));
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.step_review_edge(Edge::End, 1, window, cx);
            app.step_review_edge(Edge::End, 1, window, cx);
            assert_eq!(
                app.review.composer.as_ref().unwrap().code,
                "one\ntwo\nthree"
            );
            assert_eq!(input.read(cx).value().as_str(), "one\ntwo");
            app.step_review_edge(Edge::End, -1, window, cx);
            app.comment_instead(window, cx);
            assert_eq!(input.read(cx).value().as_str(), "one\ntwo");
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn completing_a_missing_anchor_edit_keeps_a_savable_prose_draft(cx: &mut TestAppContext) {
    let fixture = open_lane(cx, "one\ntwo\n", false).await;
    let mut note = inspector_note(&fixture.checkout, "missing", false);
    note.path = "change.txt".into();
    note.line_start = 99;
    let excerpt = note.code.clone();
    let original_id = note.id.clone();
    fixture.view.update(cx, |app, cx| {
        app.review
            .notes
            .insert(fixture.checkout.clone(), vec![note]);
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(format!("accept-review-{original_id}"))
            .is_none());
        fixture.view.update(cx, |app, cx| {
            assert!(app.review.notes[&fixture.checkout][0].outdated);
            app.review.include_outdated = true;
            app.edit_review_note(&original_id, window, cx);
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("Later edit", window, cx));
            app.copy_review(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-draft-hint").label(),
            Some("Original lines unavailable · Text edits only")
        );
        assert_eq!(
            window.find("review-insert-suggestion").disabled(),
            Some(true)
        );
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert!(draft.editing_id.is_none());
        assert!(draft.can_save(fixture.view.read(cx)));
        assert!(!draft.current(fixture.view.read(cx)));
        window.click("save-review-note", cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.review.composer.is_none());
        let saved = &app.review.notes[&fixture.checkout][0];
        assert_ne!(saved.id, original_id);
        assert_eq!(saved.content.as_str(), "Later edit");
        assert_eq!(saved.line_start, 99);
        assert!(saved.outdated);
        assert_eq!(saved.code, excerpt);
        assert_eq!(app.review.notes[&fixture.checkout].len(), 1);
    });
    close(&fixture, cx);
}

/// Suggestion text is the comment's own range, not a clipboard selection.
/// Saving the comment keeps it pending; only the final export finishes it.
#[gpui_kit::test]
async fn review_suggestion_and_export_finish_the_note_and_its_range(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    use muster_core::review::{review_note_key, ReviewContext, ReviewStorage};

    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // No draft: the header's button cannot invent a range.
        window.click("suggest-review-changes", cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                window,
                cx,
            );
            app.step_review_edge(crate::review::range::Edge::Start, -1, window, cx);
        });
        window.render_frame(cx);
        assert!(window.find("review-insert-suggestion").visible());
        window.click("review-insert-suggestion", cx);
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        assert_eq!(input.read(cx).value().as_str(), "two\nthree");
        window.render_frame(cx);
        window.press("ctrl-alt-up", cx);
        assert_eq!(input.read(cx).value().as_str(), "one\ntwo\nthree");
        window.press("ctrl-alt-down", cx);
        window.render_frame(cx);
        assert_eq!(input.read(cx).value().as_str(), "two\nthree");
        assert_eq!(window.find("save-review-note").disabled(), Some(true));
        assert!(window.find("review-use-comment").visible());
        fixture.view.update(cx, |app, cx| app.save_review_note(cx));
        assert!(fixture.view.read(cx).review.composer.is_some());
        window.click("review-use-comment", cx);
        window.render_frame(cx);
        assert!(input.read(cx).value().is_empty());
        window.click("review-insert-suggestion", cx);
        window.render_frame(cx);
        input.update(cx, |input, cx| input.set_value("two\nTHREE", window, cx));
        window.press("ctrl-alt-up", cx);
        assert_eq!(input.read(cx).value().as_str(), "two\nTHREE");
        window.press("ctrl-alt-down", cx);
        window.render_frame(cx);
        window.click("review-use-comment", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-insert-suggestion").disabled(),
            Some(true)
        );
        window.click("review-insert-suggestion", cx);
        window.click("suggest-review-changes", cx);
        assert_eq!(
            input.read(cx).value().as_str(),
            "two\nTHREE",
            "a suggestion never replaces existing writing"
        );
        assert!(
            !fixture
                .view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .suggestion
        );
        input.update(cx, |input, cx| input.set_value("", window, cx));
        window.render_frame(cx);
        window.click("review-insert-suggestion", cx);
        input.update(cx, |input, cx| input.set_value("two\nTHREE", window, cx));
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.find("resume-review-note").visible());
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        window.click("save-review-note", cx);
        window.render_frame(cx);
        let id = fixture.view.read(cx).review.notes[&fixture.checkout][0]
            .id
            .clone();
        fixture
            .view
            .update(cx, |app, cx| app.edit_review_note(&id, window, cx));
        window.render_frame(cx);
        assert!(window.find("review-use-comment").visible());
        window.click("cancel-review-note", cx);
    })
    .unwrap();
    let (mut notes, repo, checkout) = fixture.view.read_with(cx, |app, _| {
        assert!(app.review.composer.is_none());
        assert_eq!(
            app.review.notes_for(&fixture.checkout, None),
            1,
            "the composer's Save is not an export"
        );
        (
            app.review.notes[&fixture.checkout].clone(),
            app.navigation
                .repos
                .iter()
                .find(|repo| repo.id == fixture.repo_id)
                .unwrap()
                .clone(),
            app.navigation.checkout(&fixture.checkout).unwrap().clone(),
        )
    });
    let mut other = notes[0].clone();
    other.id = "other-note".into();
    other.path = "other.txt".into();
    other.content = "An ordinary comment".into();
    notes.push(other);
    fixture.view.update(cx, |app, _| {
        app.review
            .notes
            .insert(fixture.checkout.clone(), notes.clone());
    });
    let completed = notes.iter().map(review_note_key).collect();
    let note_paths = notes
        .iter()
        .map(|note| note.path.clone())
        .collect::<std::collections::HashSet<_>>();
    let markdown = muster_core::review::build_review_markdown(&notes, &ReviewContext::default());
    assert!(markdown.contains("## change.txt"));
    assert!(markdown.contains("## other.txt"));
    assert!(
        markdown.contains("two\nthree"),
        "the anchor still contains the original code"
    );
    assert!(markdown.contains("```suggestion\ntwo\nTHREE\n```"));
    assert!(markdown.contains("> An ordinary comment"));
    assert_eq!(markdown.matches("Suggested replacement").count(), 1);

    fixture.view.update(cx, |app, cx| {
        app.finish_review_export(
            &fixture.checkout,
            &completed,
            note_paths.clone(),
            Err("export failed".into()),
            cx,
        );
        assert_eq!(app.review.notes_for(&fixture.checkout, None), 2);
        assert!(app.review.exported.is_none());
        assert!(app.review_selection_range().is_some());
    });
    let path = muster_core::files::export_review_markdown(
        &repo,
        &checkout,
        ReviewStorage::Workdir,
        "2026-03-14-1532",
        &markdown,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), markdown);
    fixture.view.update(cx, |app, cx| {
        app.finish_review_export(
            &fixture.checkout,
            &completed,
            note_paths.clone(),
            Ok(path),
            cx,
        );
        assert_eq!(app.review.exported.as_ref().unwrap().note_paths, note_paths);
        assert_eq!(app.review.notes_for(&fixture.checkout, None), 0);
        assert!(app.review_selection_range().is_none());
        assert!(app.review.marked.is_none());
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(format!("review-card-{}", notes[0].id))
            .is_none());
        assert!(window.try_find("review-exported-path").is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_output_rechecks_unopened_files_against_the_index(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    let checkout = &fixture.checkout;
    for name in ["file.rs", "hidden.rs"] {
        std::fs::write(fixture.root.join(name), "value\n").unwrap();
    }
    super::run_git(&fixture.root, &["add", "file.rs", "hidden.rs"]);
    fixture.view.update(cx, |app, cx| {
        app.navigation.review_storage = muster_core::review::ReviewStorage::Workdir;
        app.set_diff_origin(DiffOrigin::Staged, cx);
        app.open_changes(checkout, Some("file.rs".into()), cx);
    });
    assert!(draw_until(&fixture, cx, "review-patch"));
    // The index changes while the worktree still has the reviewed bytes.
    std::fs::write(fixture.root.join("hidden.rs"), "changed\n").unwrap();
    super::run_git(&fixture.root, &["add", "hidden.rs"]);
    std::fs::write(fixture.root.join("hidden.rs"), "value\n").unwrap();
    for copy in [true, false] {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let mut hidden = inspector_note(checkout, "unopened", false);
                hidden.path = "hidden.rs".into();
                app.review.notes.insert(
                    checkout.clone(),
                    vec![inspector_note(checkout, "current", false), hidden],
                );
                if copy {
                    app.copy_review(window, cx);
                } else {
                    app.export_review(window, cx);
                }
            });
        })
        .unwrap();
        cx.wait_for(fixture.handle, Duration::from_secs(15), |_, cx| {
            !fixture.view.read(cx).review.exporting
        })
        .await;
        fixture.view.read_with(cx, |app, cx| {
            let body = if copy {
                cx.read_from_clipboard().unwrap().text().unwrap()
            } else {
                std::fs::read_to_string(&app.review.exported.as_ref().unwrap().path).unwrap()
            };
            assert!(
                body.contains("> current") && !body.contains("> unopened"),
                "{body}"
            );
            assert_eq!(app.review.notes[checkout].len(), 1);
            assert!(app.review.notes[checkout][0].outdated);
            assert_eq!(app.review.notes[checkout][0].id, "unopened");
        });
    }
    // An all-stale review must not replace the clipboard with an empty document.
    cx.update_window(fixture.handle, |_, window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("keep".into()));
        fixture.view.update(cx, |app, cx| {
            app.review.notes.get_mut(checkout).unwrap()[0].outdated = false;
            app.copy_review(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(15), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    fixture.view.read_with(cx, |app, cx| {
        assert!(app.review.notes[checkout][0].outdated);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("keep")
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn copying_a_review_keeps_an_open_edit(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    assert!(draw_until(&fixture, cx, "review-patch"));
    let original = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            fixture.view.update(cx, |app, cx| {
                app.begin_review_note(
                    &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                    window,
                    cx,
                );
                let input = app.review.composer.as_ref().unwrap().input.clone();
                input.update(cx, |input, cx| input.set_value("sent comment", window, cx));
                app.save_review_note(cx);
                let original = app.review.notes[&fixture.checkout][0].clone();

                app.edit_review_note(&original.id, window, cx);
                let input = app.review.composer.as_ref().unwrap().input.clone();
                input.update(cx, |input, cx| {
                    input.set_value("new edit during copy", window, cx)
                });
                app.copy_review(window, cx);
                original
            })
        })
        .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    cx.update_window(fixture.handle, |_, _, cx| {
        fixture.view.update(cx, |app, cx| {
            assert_eq!(app.review.notes_for(&fixture.checkout, None), 0);
            let composer = app.review.composer.as_ref().unwrap();
            assert!(composer.editing_id.is_none());
            assert_eq!(
                composer.input.read(cx).value().as_str(),
                "new edit during copy"
            );
            app.save_review_note(cx);
            let remaining = &app.review.notes[&fixture.checkout];
            assert_eq!(remaining.len(), 1);
            assert_ne!(remaining[0].id, original.id);
            assert_eq!(remaining[0].content, "new edit during copy".into());
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_navigation_cycles_loaded_notes_without_replacing_the_mark(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("file.rs"), "one\ntwo\nthree\n").unwrap();
    let id = fixture.checkout.clone();
    fixture.view.update(cx, |app, cx| {
        let notes = [
            ("first", "file.rs", 1, "one"),
            ("elsewhere", "else.rs", 1, "missing"),
            ("last", "file.rs", 3, "three"),
        ];
        app.review.notes.insert(
            id.clone(),
            notes
                .into_iter()
                .map(|(key, path, line, code)| ReviewNote {
                    id: key.into(),
                    checkout_id: id.clone(),
                    path: path.into(),
                    side: ReviewSide::New,
                    line_start: line,
                    line_end: None,
                    content: key.into(),
                    code: code.into(),
                    code_hash: review_anchor_hash(code),
                    outdated: false,
                })
                .collect(),
        );
        app.open_changes(&id, Some("file.rs".into()), cx);
    });
    assert!(draw_until(&fixture, cx, "review-next"));
    cx.update_window(fixture.handle, |_, window, cx| {
        let mark = DiffLineRange::new("file.rs", DiffSide::Modified, 2, 2);
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        state.update(cx, |state, cx| {
            state.set_selected_lines(Some(mark.clone()), cx)
        });
        for (button, expected) in [
            ("review-next", "first"),
            ("review-next", "last"),
            ("review-next", "first"),
            ("review-previous", "last"),
        ] {
            window.render_frame(cx);
            window.click(button, cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .within(format!("review-card-{expected}"))
                    .find("review-note-heading")
                    .selected(),
                Some(true)
            );
            let diff = &fixture.view.read(cx).diff_pane;
            assert_eq!(
                diff.diff_view.as_ref().unwrap().note_cursor.as_deref(),
                Some(expected)
            );
            assert_eq!(state.read(cx).selected_lines().as_ref(), Some(&mark));
            assert_eq!(diff.open_diff, Some((id.clone(), Some("file.rs".into()))));
        }
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_toolbar_separates_the_title_from_the_selected_action(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    fixture.view.update(cx, |app, cx| {
        app.navigation.panels_visible = false;
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(gpui_kit::size(px(600.), px(800.)));
        window.bounds_changed(cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-primary-action"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("review-primary-action").label(), Some("Copy"));
        for id in [
            "review-storage",
            "clear-review-exports",
            "export-review",
            "review-outdated",
        ] {
            assert!(
                window.try_find(id).is_none(),
                "{id} should not crowd the toolbar"
            );
        }
        let toolbar = window.find("review-title-row").bounds();
        let action = window.find("review-primary-action").bounds();
        let chooser = window.find("review-destination").bounds();
        let controls = [
            action,
            chooser,
            window.find("suggest-review-changes").bounds(),
            window.find("diff-open-source-change.txt").bounds(),
            window.find("close-diff").bounds(),
        ];
        for control in controls {
            assert!(control.top() >= toolbar.top() && control.bottom() <= toolbar.bottom());
            assert!(control.left() >= px(0.) && control.right() <= px(600.));
        }
        // The chooser is the right half of the same button, not a control beside
        // it: no gap between them, and both halves within one split's bounds.
        assert_eq!(action.right(), chooser.left());
        assert_eq!(action.top(), chooser.top());
        assert_eq!(action.bottom(), chooser.bottom());
        let split = window.find("review-export").bounds();
        assert_eq!(split.left(), action.left());
        assert_eq!(split.right(), chooser.right());
        // The chooser half carries no text of its own any more — it is the
        // caret, and it says what it is rather than which destination is chosen.
        assert_eq!(
            window.find("review-destination").label(),
            Some("Review actions")
        );
        assert_eq!(
            window.find("review-output-hint").label(),
            Some("Save a note to enable review actions.")
        );

        assert!(action.left() > toolbar.left());
        window.click("review-primary-action", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(!app.review.exporting);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("review-destination", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "popup-menu"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.within("popup-menu").find(0usize).label(),
            Some("Copy review")
        );
        assert_eq!(
            window.within("popup-menu").find(1usize).label(),
            Some("Save as Markdown file")
        );
        assert!(window.within("popup-menu").try_find(2usize).is_none());
        for index in [0usize, 1] {
            assert_eq!(
                window.within("popup-menu").find(index).disabled(),
                Some(true)
            );
        }
        window.press("escape", cx);
    })
    .unwrap();

    close(&fixture, cx);
}

#[gpui_kit::test]
fn compact_switcher_keeps_search_and_panel_actions_reachable(cx: &mut TestAppContext) {
    for width in [200., 260., 480.] {
        let fixture = open_git_with(cx, move |nav| nav.panel_width = width);
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let mut status = status_of(&[("src/lib.rs", "M")]);
                for n in 1..1000 {
                    let mut file = status.files[0].clone();
                    file.path = format!("src/file-{n}.rs");
                    status.files.push(file);
                }
                app.files_panel
                    .git_status
                    .insert(fixture.checkout.clone(), status);
                app.files_panel
                    .git_status_running
                    .insert(fixture.checkout.clone());
                cx.notify();
            });
            for stacked in [false, true] {
                window.render_frame(cx);
                window.render_frame(cx);
                let panel = window.find("inspector-panel").bounds();
                let files = window.find("inspector-files").bounds();
                let changes = window.find("inspector-changes").bounds();
                let count = window.find("inspector-changes-count").bounds();
                let find = window.find("inspector-find-files").bounds();
                let dock = window.find("inspector-layout").bounds();
                let hide = window.find("inspector-hide").bounds();
                assert_eq!(files.size.height, px(24.));
                assert!(files.left() >= panel.left() && files.right() <= changes.left());
                assert!(count.left() >= changes.left() && count.right() <= changes.right());
                assert!(changes.right() <= dock.left() && dock.right() <= hide.left());
                assert!(hide.right() <= panel.right());
                if stacked || width < 260. {
                    assert!(find.left() >= changes.right() && find.right() <= dock.left());
                } else {
                    assert!(find.top() >= files.bottom());
                    assert!(find.size.width >= panel.size.width - px(20.));
                }
                if stacked {
                    let heading = window.find("workspaces-heading").bounds();
                    let workspaces = window.find("sidebar-workspaces").bounds();
                    let open = window.find("sidebar-open").bounds();
                    let add = window.find("add-workspace").bounds();
                    assert_eq!(
                        workspaces.origin - heading.origin,
                        files.origin - panel.origin
                    );
                    assert_eq!(workspaces.size.height, files.size.height);
                    assert_eq!(add.size, hide.size);
                    assert_eq!(heading.right() - add.right(), panel.right() - hide.right());
                    assert_eq!(add.left() - open.right(), find.left() - changes.right());
                } else {
                    window.click("inspector-layout", cx);
                }
            }
            window.click("inspector-changes", cx);
            window.render_frame(cx);
            assert_eq!(window.find("inspector-changes").selected(), Some(true));
            assert!(window.try_find("inspector-find-files").is_none());
            window.click("inspector-files", cx);
            window.render_frame(cx);
            assert_eq!(window.find("inspector-files").selected(), Some(true));
        })
        .unwrap();
        close(&fixture, cx);
    }
}

#[gpui_kit::test]
fn saved_notes_fit_the_narrow_and_stacked_changes_inspector(cx: &mut TestAppContext) {
    use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};

    let directory = tempfile::tempdir().unwrap();
    let repo = Repo::plain(directory.path(), "test").unwrap();
    let checkout = repo.checkouts[0].id.clone();
    let (handle, view) = open_over_with(
        navigation::OpenedDirectory {
            repo,
            checkout_id: checkout.clone(),
        },
        cx,
        |navigation| {
            navigation.panel_width = 200.;
            navigation.column_sidebar_share = 0.90;
        },
    );
    view.update(cx, |app, cx| {
        app.navigation.repos[0].kind = RepoKind::Git;
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.files_panel
            .git_status
            .insert(checkout.clone(), status_of(&[("file.rs", "M")]));
        let notes = (0..12)
            .map(|index| ReviewNote {
                id: format!("note-{index}"),
                checkout_id: checkout.clone(),
                path: "file.rs".into(),
                side: ReviewSide::New,
                line_start: index + 1,
                line_end: None,
                content: "Check the return type".into(),
                code: "value".into(),
                code_hash: review_anchor_hash("value"),
                outdated: index == 0,
            })
            .collect();
        app.review.notes.insert(checkout, notes);
        cx.notify();
    });
    cx.update_window(handle, |_, window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        let scroll = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-600.)));
        for stacked in [false, true] {
            if stacked {
                window.click("inspector-layout", cx);
            }
            window.render_frame(cx);
            window.render_frame(cx);
            let panel = window.find("inspector-panel").bounds();
            let dock = window.find("inspector-layout").bounds();
            let toggle = window.find("changes-review-toggle");
            assert_eq!(toggle.label(), Some("Review notes: 12 saved · 11 included"));
            assert_eq!(toggle.expanded(), Some(true));
            assert!(toggle.bounds().right() <= panel.right(), "{panel:?}");
            if stacked {
                assert_eq!(panel.size.height, px(120.));
                assert_eq!(panel.bottom(), window.viewport_size().height);
                let file = window.find("change-control-file.rs").bounds();
                let root = window.find("change-context-file.rs").bounds();
                assert!(root.size.width > px(0.) && root.right() <= file.right());
                assert!(file.bottom() <= toggle.bounds().top());
                let summary = window.find("changes-compact-summary").bounds();
                assert!(summary.left() >= toggle.bounds().right());
                assert!(summary.right() <= window.find("changes-open-review").bounds().left());
                assert!(toggle.bounds().bottom() <= panel.bottom());
                assert!(file.origin.y >= window.find("all-changes").bounds().bottom());
                assert!(file.origin.y >= dock.bottom());
                window.scroll("all-changes", scroll, cx);
                window.render_frame(cx);
            } else {
                assert_eq!(panel.size.width, px(200.));
            }
            let row_width = window.find("all-changes").bounds().size.width;
            let check_note = |window: &mut Window, id: &'static str| {
                let note = window.find(id);
                let row = note.bounds();
                assert!(note.visible());
                assert_eq!(row.size.width, row_width);
                assert!(row.origin.y >= window.find("changes-review-toggle").bounds().bottom());
                assert!(row.right() <= panel.right() && row.bottom() <= panel.bottom());
                assert!(
                    row.bottom() <= window.viewport_size().height,
                    "{row:?} in {panel:?}"
                );
            };
            check_note(window, "review-entry-open-note-0");
            window.scroll("review-entry-open-note-0", scroll, cx);
            window.render_frame(cx);
            check_note(window, "review-entry-open-note-11");
            assert_eq!(window.find("inspector-layout").bounds(), dock);
            window.click("changes-review-toggle", cx);
            window.render_frame(cx);
            assert!(window.try_find("review-entry-open-note-11").is_none());
            assert_eq!(window.find("changes-review-toggle").expanded(), Some(false));
            window.click("changes-review-toggle", cx);
            window.render_frame(cx);
            assert!(!view.read(cx).files_panel.review_notes_collapsed);
            if stacked {
                check_note(window, "review-entry-open-note-0");
            }
        }
    })
    .unwrap();
    close_window(handle, &view, cx);
}

#[gpui_kit::test]
async fn opening_a_saved_note_checks_its_own_worktree_and_refreshes_eligibility(
    cx: &mut TestAppContext,
) {
    use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};

    let fixture = open_git(cx);
    let (other, _) = add_worktree(&fixture, cx);
    let path = "shared.rs";
    std::fs::write(fixture.root.join(path), "new value\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.files_panel.inspector_tab = InspectorTab::Changes;
        for (checkout, id) in [(&fixture.checkout, "here"), (&other, "there")] {
            app.review.notes.insert(
                checkout.clone(),
                vec![ReviewNote {
                    id: id.into(),
                    checkout_id: checkout.clone(),
                    path: path.into(),
                    side: ReviewSide::New,
                    line_start: 1,
                    line_end: None,
                    content: id.into(),
                    code: "old value".into(),
                    code_hash: review_anchor_hash("old value"),
                    outdated: false,
                }],
            );
        }
        app.diff_pane.open_diff = Some((other.clone(), Some(path.into())));
        cx.notify();
    });
    assert!(draw_until(&fixture, cx, "review-entry-open-here"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(window.try_find("review-entry-open-there").is_none());
        assert!(window.try_find("review-primary-action").is_none());
        window.click("review-entry-open-here", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        let review = &fixture.view.read(cx).review;
        review.notes[&fixture.checkout][0].outdated
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        assert_eq!(
            app.diff_pane.open_diff,
            Some((fixture.checkout.clone(), Some(path.into())))
        );
        assert!(!app.review.notes[&other][0].outdated);
        assert_eq!(
            window.find("review-note-count").label(),
            Some("Review notes: 1 saved · 0 included")
        );
        assert_eq!(
            window.find("review-note-count").label(),
            window.find("changes-review-toggle").label()
        );
        assert_eq!(
            window.find("review-anchor-status-here").label(),
            Some("Outdated · Excluded from review")
        );
        assert_eq!(window.find("review-primary-action").disabled(), Some(true));
        assert_eq!(
            window.find("review-output-hint").label(),
            Some("Only outdated notes. Include them to export.")
        );
        window.click("review-outdated", cx);
        window.render_frame(cx);
        assert!(window.try_find("review-output-hint").is_none());
        assert_eq!(
            window.find("review-note-count").label(),
            Some("Review notes: 1 saved · 1 included")
        );
        assert_eq!(
            window.find("review-anchor-status-here").label(),
            Some("Outdated · Included in review")
        );
        {
            fixture.view.update(cx, |app, cx| {
                app.review.exporting = true;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find("review-primary-action").disabled(), Some(true));
            assert_eq!(window.find("review-destination").disabled(), Some(true));
            assert_eq!(
                window.find("review-output-hint").label(),
                Some("Review operation in progress…")
            );
        }
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn copying_a_review_completes_only_the_included_notes_without_saving(
    cx: &mut TestAppContext,
) {
    use muster_core::review::{
        build_review_markdown, local_review_timestamp, review_anchor_hash, ReviewContext,
        ReviewNote, ReviewSide, ReviewStorage,
    };
    let fixture = open_git(cx);
    let path = "change.rs";
    std::fs::write(fixture.root.join(path), "fn first() {}\nfn second() {}\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.navigation.review_storage = ReviewStorage::Workdir;
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.open_changes(&fixture.checkout, Some(path.into()), cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        let app = fixture.view.read(cx);
        app.files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), path.into()))
    })
    .await;
    let current = ReviewNote {
        id: "current".into(),
        checkout_id: fixture.checkout.clone(),
        path: path.into(),
        side: ReviewSide::New,
        line_start: 1,
        line_end: None,
        content: "Check the return type".into(),
        code: "fn first() {}".into(),
        code_hash: review_anchor_hash("fn first() {}"),
        outdated: false,
    };
    let outdated = ReviewNote {
        id: "outdated".into(),
        line_start: 2,
        content: "Rename this function".into(),
        code: "fn previous() {}".into(),
        code_hash: review_anchor_hash("fn previous() {}"),
        outdated: true,
        ..current.clone()
    };
    let receipt = fixture.root.join("previous.md");
    fixture.view.update(cx, |app, cx| {
        app.review.notes.insert(
            fixture.checkout.clone(),
            vec![current.clone(), outdated.clone()],
        );
        app.review.exported = Some(crate::review::ExportedReview {
            checkout_id: fixture.checkout.clone(),
            path: receipt.clone(),
            note_paths: [path.into()].into(),
        });
        cx.notify();
    });
    assert!(draw_until(&fixture, cx, "copy-review-outdated"));
    let (date, _) = local_review_timestamp().unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("changes-review-toggle").label(),
            Some("Review notes: 2 saved · 1 included")
        );
        assert!(window
            .find("review-entry-open-outdated")
            .label()
            .unwrap()
            .contains("Outdated"));
        window.click("changes-review-toggle", cx);
        window.render_frame(cx);
        assert!(window.try_find("review-entry-open-outdated").is_none());
        window.click("changes-review-toggle", cx);
        window.render_frame(cx);
        assert!(window.try_find("review-entry-open-outdated").is_some());
        window.click("copy-review-outdated", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "## change.rs\n\n```rust{2}\nfn previous() {}\n```\n\n> Rename this function"
        );
        let app = fixture.view.read(cx);
        assert_eq!(
            app.interaction.toasts.latest_info(),
            Some("Note copied. Its anchor changed since it was written.")
        );
        assert_eq!(app.review.notes[&fixture.checkout].len(), 2);
        window.click("review-primary-action", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        let app = fixture.view.read(cx);
        assert_eq!(app.review.notes[&fixture.checkout], [outdated]);
        assert_eq!(app.review.exported.as_ref().unwrap().path, receipt);
        let markdown = cx.read_from_clipboard().unwrap().text().unwrap();
        let range = app.review_range(
            app.navigation.checkout(&fixture.checkout).unwrap(),
            &app.effective_origin(&fixture.checkout),
        );
        let expected = |date: &str| {
            build_review_markdown(
                std::slice::from_ref(&current),
                &ReviewContext {
                    date,
                    language: crate::document::syntax_language,
                    range: &range,
                },
            )
        };
        // The worker may have crossed local midnight.
        if markdown != expected(&date) {
            assert_eq!(markdown, expected(&local_review_timestamp().unwrap().0));
        }
        window.render_frame(cx);
        assert_eq!(
            window.find("changes-review-toggle").label(),
            Some("Review notes: 1 saved · 0 included")
        );
        window.click("review-outdated", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("changes-review-toggle").label(),
            Some("Review notes: 1 saved · 1 included")
        );
        window.click("review-destination", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "popup-menu"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.within("popup-menu").click(0usize, cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    fixture.view.read_with(cx, |app, cx| {
        assert_eq!(app.review.notes_for(&fixture.checkout, None), 0);
        assert_eq!(app.review.exported.as_ref().unwrap().path, receipt);
        let text = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(text.contains("> Rename this function"));
        assert!(!text.contains("> Check the return type"));
    });
    assert!(!fixture.root.join(".muster/reviews").exists());
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_copy_matches_the_file_after_a_failed_save_and_retry(cx: &mut TestAppContext) {
    use muster_core::review::{review_anchor_hash, ReviewContent, ReviewStorage};
    let fixture = open_git(cx);
    let checkout = &fixture.checkout;
    std::fs::write(fixture.root.join("file.rs"), "value\n\n").unwrap();
    let comment = inspector_note(checkout, "Explain this", false);
    let mut proposal = inspector_note(checkout, "replacement", false);
    proposal.line_start = 2;
    proposal.code.clear();
    proposal.code_hash = review_anchor_hash("");
    proposal.content = ReviewContent::Suggestion {
        replacement: "    let x = 2;  \n\n    // ```".into(),
    };
    let notes = vec![comment, proposal];
    fixture.view.update(cx, |app, cx| {
        app.navigation.review_storage = ReviewStorage::Workdir;
        app.open_changes(checkout, Some("file.rs".into()), cx);
        app.review.notes.insert(checkout.clone(), notes.clone());
    });
    assert!(draw_until(&fixture, cx, "review-patch"));
    let blocked = fixture
        .root
        .join(muster_core::profile::Profile::active().directory());
    std::fs::write(&blocked, "not a directory").unwrap();
    let save = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                app.export_review(window, cx);
                assert!(app.review.exporting);
            });
        })
        .unwrap();
    };
    save(cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.review.notes[checkout], notes);
        assert!(app.review.exported.is_none());
        assert!(app.interaction.toasts.latest_error().is_some());
    });
    assert_eq!(
        std::fs::read_to_string(&blocked).unwrap(),
        "not a directory"
    );
    std::fs::rename(&blocked, fixture.root.join("preserved")).unwrap();
    save(cx);
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    let saved = fixture.view.read_with(cx, |app, _| {
        assert_eq!(app.review.notes_for(checkout, None), 0);
        std::fs::read_to_string(&app.review.exported.as_ref().unwrap().path).unwrap()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            app.review.notes.insert(checkout.clone(), notes);
            app.copy_review(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    fixture.view.read_with(cx, |app, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        // Only the date may roll over between the two independent exports.
        let body = |text: &str| {
            let (header, body) = text.split_once("\n\n").unwrap();
            assert!(header.starts_with("<!-- muster-review-export -->\n# Code Review "));
            body.to_owned()
        };
        assert_eq!(body(&copied), body(&saved));
        assert!(copied.contains("> Explain this"));
        assert!(copied.contains("````suggestion\n    let x = 2;  \n\n    // ```\n````"));
        assert!(copied.contains("{2}\n\n```"));
        assert_eq!(app.review.notes_for(checkout, None), 0);
    });
    close(&fixture, cx);
}

/// Where the notes went is a row beside the button that put them there, not a
/// message that was true for a moment: the file is the answer to "did my Save do
/// anything", and it is the thing somebody hands to a teammate, so it is copyable.
#[gpui_kit::test]
async fn a_saved_review_names_the_file_it_wrote_and_copies_that_path(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    for path in ["change.txt", "other.txt", "unexported.txt"] {
        std::fs::write(fixture.root.join(path), "one\ntwo\n").unwrap();
    }
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        let app = fixture.view.read(cx);
        app.files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    let path = fixture.root.join(".muster/reviews/2026-03-14-1532.md");
    let written = path.display().to_string();
    fixture.view.update(cx, |app, cx| {
        app.review.exported = Some(crate::review::ExportedReview {
            checkout_id: fixture.checkout.clone(),
            path,
            note_paths: ["change.txt".into(), "other.txt".into()].into(),
        });
        cx.notify();
    });
    assert!(draw_until(&fixture, cx, "review-exported-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("review-exported-path").visible(),
            "the file the save wrote is on screen beside the button that saved it"
        );
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "something else".to_owned(),
        ));
        window.click("copy-review-export-path", cx);
        assert_eq!(
            cx.read_from_clipboard().map(|item| item.text()),
            Some(Some(written.clone())),
            "the icon beside the path is what puts it on the clipboard"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.interaction.toasts.latest_info(),
            Some("Path copied to clipboard")
        )
    });
    // File navigation hides the receipt without forgetting it; All changes still
    // answers for the whole checkout, even with an unexported file in the diff.
    for (selected, visible) in [
        (Some("unexported.txt"), false),
        (None, true),
        (Some("change.txt"), true),
        (Some("other.txt"), true),
    ] {
        fixture.view.update(cx, |app, cx| {
            app.open_changes(&fixture.checkout, selected.map(str::to_owned), cx);
        });
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.try_find("review-exported-path").is_some(),
                visible,
                "receipt scope for {selected:?}"
            );
            assert_eq!(
                window.try_find("copy-review-export-path").is_some(),
                visible,
                "copy scope for {selected:?}"
            );
            if visible {
                window.click("copy-review-export-path", cx);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some(written.clone())
                );
            }
        })
        .unwrap();
    }
    // The file outlives the diff it came from, so a save for another checkout is
    // not this change set's file and is not named by this toolbar.
    fixture.view.update(cx, |app, cx| {
        app.review.exported = Some(crate::review::ExportedReview {
            checkout_id: "checkout:/somewhere/else".into(),
            path: std::path::PathBuf::from("/elsewhere/2026-03-14-1532.md"),
            note_paths: ["other.txt".into()].into(),
        });
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("review-exported-path").is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

/// The file's path is a path somebody pastes somewhere else, so the icon beside
/// the name in the document's header puts it on the clipboard.
///
/// It is the file's own path on the disk and not the name it has inside the
/// checkout: a name is only a path for the checkout it is in.
#[gpui_kit::test]
async fn the_document_header_copies_the_files_path(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("notes.md"), "# Notes\n").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.request_document(repo, checkout, "notes.md".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    let expected = fixture.view.read_with(cx, |app, _| {
        let root = app
            .navigation
            .checkout(&fixture.checkout)
            .unwrap()
            .path
            .clone();
        std::path::Path::new(&root)
            .join("notes.md")
            .display()
            .to_string()
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // The icon is beside the name and not at the end of the header, which is
        // where the name of a file and the path of the same file meet.
        let name = window.find("document-path").bounds();
        let icon = window.find("copy-document-path").bounds();
        let gap = icon.left().as_f32() - name.right().as_f32();
        assert!(
            (0. ..=16.).contains(&gap),
            "the icon is drawn beside the name of the file, not at the end of the header"
        );
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "something else".to_owned(),
        ));
        window.click("copy-document-path", cx);
        assert_eq!(
            cx.read_from_clipboard().map(|item| item.text()),
            Some(Some(expected.clone())),
            "the icon beside the name is what puts the file's path on the clipboard"
        );
        assert_eq!(
            fixture.view.read(cx).interaction.toasts.latest_info(),
            Some("Path copied to clipboard")
        );
    })
    .unwrap();
    close(&fixture, cx);
}

async fn open_lane(cx: &mut TestAppContext, text: &str, all: bool) -> GitFixture {
    let fixture = open_git(cx);
    let key = (fixture.checkout.clone(), "change.txt".to_owned());
    std::fs::write(fixture.root.join(&key.1), text).unwrap();
    fixture.view.update(cx, |app, cx| {
        if all {
            app.diff_pane.expanded_diffs.insert(key.clone());
        }
        app.open_changes(&fixture.checkout, (!all).then(|| key.1.clone()), cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture
}

#[gpui_kit::test]
async fn returning_from_source_restores_the_patch_and_editor_independently(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_lane(cx, &"one line\n".repeat(900), false).await;
    let key = (fixture.checkout.clone(), "change.txt".to_owned());
    let mark = DiffLineRange::new("change.txt", DiffSide::Modified, 110, 111);
    let (state, top, y) = cx
        .update_window(fixture.handle, |_, window, cx| {
            let state = fixture
                .view
                .read(cx)
                .diff_pane
                .diff_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            state.update(cx, |patch, cx| {
                patch.set_selected_lines(Some(mark.clone()), cx)
            });
            for _ in 0..10 {
                window.scroll(
                    "review-patch",
                    gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-219.))),
                    cx,
                );
                window.render_frame(cx);
            }
            let top = state
                .read(cx)
                .top_visible_line(DiffSide::Modified)
                .unwrap()
                .line();
            assert!(top > 40);
            let y = lane(window, top + 2).y;
            window.click("diff-open-source-change.txt", cx);
            (state, top, y)
        })
        .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    let (editor, selection, offset) = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(
                window.find("select-view-diff:change.txt").bounds().bottom()
                    <= window.find("select-view-change.txt").bounds().top()
            );
            let editor = fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            window.press("shift-right", cx);
            window.render_frame(cx);
            let selection = editor.read(cx).selected_text().to_string();
            assert!(!selection.is_empty());
            window.scroll(
                ("input", editor.entity_id()),
                gpui_kit::ScrollDelta::Lines(point(0., -9.)),
                cx,
            );
            window.render_frame(cx);
            let offset = editor.read(cx).scroll_offset();
            assert!(offset.y < px(0.));
            window.click("select-view-diff:change.txt", cx);
            (editor, selection, offset)
        })
        .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let view = fixture.view.read(cx).diff_pane.diff_view.as_ref().unwrap();
        assert_eq!(view.state, state);
        assert_eq!(
            state
                .read(cx)
                .top_visible_line(DiffSide::Modified)
                .unwrap()
                .line(),
            top
        );
        assert_eq!(lane(window, top + 2).y, y);
        assert_eq!(state.read(cx).selected_lines(), Some(mark));
        assert!(state.read(cx).focus_handle(cx).is_focused(window));
        window.click("select-view-change.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            fixture
                .view
                .read(cx)
                .document_pane
                .document_view
                .as_ref()
                .unwrap()
                .state,
            editor
        );
        assert!(editor.read(cx).focus_handle(cx).is_focused(window));
        assert_eq!(editor.read(cx).selected_text().to_string(), selection);
        assert_eq!(editor.read(cx).scroll_offset(), offset);
        window.hover("select-view-diff:change.txt", cx);
        window.click("close-view-diff:change.txt", cx);
        window.render_frame(cx);
        assert!(window.try_find("select-view-diff:change.txt").is_none());
        assert_eq!(window.find("select-view-change.txt").selected(), Some(true));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn returning_to_all_changes_keeps_the_expanded_file_and_scroll(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::DiffSide;
    let fixture = open_lane(cx, &"sample\n".repeat(800), true).await;
    let key = (fixture.checkout.clone(), "change.txt".to_owned());
    let y = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.press("end", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let y = lane(window, 800).y;
            window.click("diff-pinned-open-file-change.txt", cx);
            y
        })
        .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click("select-view-changes", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx);
        assert!(!state.is_file_collapsed("change.txt"));
        assert!(state.top_visible_line(DiffSide::Modified).unwrap().line() > 700);
        assert_eq!(lane(window, 800).y, y);
    })
    .unwrap();
    close(&fixture, cx);
}

fn lane(window: &Window, line: usize) -> Point<Pixels> {
    window.find(("review-new", line)).bounds().center()
}

#[gpui_kit::test]
async fn comment_lane_follows_jumps_and_scrolls_back_past_the_sticky_header(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
    let fixture = open_lane(cx, &"one line\n".repeat(2_000), true).await;
    let (first, edge) = cx
        .update_window(fixture.handle, |_, window, cx| {
            let state = fixture
                .view
                .read(cx)
                .diff_pane
                .diff_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            window.press("end", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let last = window.find(("review-new", 2_000usize)).bounds();
            assert!(window
                .find("review-patch")
                .bounds()
                .contains(&last.center()));
            window.press("home", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.find(("review-new", 1usize)).visible());
            // Scroll farther than the marker budget without any explicit
            // reveal call. The wheel moves GPUI's list, not the window.
            for _ in 0..16 {
                window.scroll(
                    "review-patch",
                    gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-320.))),
                    cx,
                );
                window.render_frame(cx);
            }
            let top = state
                .read(cx)
                .top_visible_line(DiffSide::Modified)
                .unwrap()
                .line();
            assert!(top > 100, "wheel stayed near line {top}");
            assert!(window.find(("review-new", top + 3)).visible());
            for line in [1_750, 104, 1_100] {
                state.update(cx, |diff, cx| {
                    diff.scroll_to_line(
                        DiffLinePosition::new("change.txt", DiffSide::Modified, line),
                        cx,
                    )
                });
                window.render_frame(cx);
                window.render_frame(cx);
                let view = fixture.view.read(cx).diff_pane.diff_view.as_ref().unwrap();
                let marker_count = view
                    .visible_markers(state.read(cx), window.viewport_size().height)
                    .len();
                assert!(
                    marker_count > 0 && marker_count < 150,
                    "indexed {marker_count} controls for one viewport"
                );
                let below_header = lane(window, line + 3);
                assert!(window.find("review-patch").bounds().contains(&below_header));
            }
            let header = window.find("diff-pinned-file-change.txt").bounds();
            let first = lane(window, 1_108);
            let edge = point(first.x, header.bottom() + px(6.));
            pointer_move(window, first, None, cx);
            pointer_down(window, first, cx);
            pointer_move(window, edge, Some(MouseButton::Left), cx);
            window.render_frame(cx);
            (
                fixture.view.read(cx).comment_preview().unwrap().start(),
                edge,
            )
        })
        .unwrap();
    for _ in 0..4 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        let after = fixture.view.read(cx).comment_preview().unwrap().start();
        assert!(after < first, "edge scroll up: {first} → {after}");
        let over_header = edge - point(px(0.), px(12.));
        pointer_move(window, over_header, Some(MouseButton::Left), cx);
        pointer_up(window, over_header, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        assert!(fixture.view.read(cx).comment_preview().is_none());
        let from = lane(window, 1_108);
        let to = lane(window, 1_110);
        drag_pointer(window, from, to, cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!((draft.line_start, draft.line_end), (1_108, 1_110));
        assert_eq!(draft.code, "one line\none line\none line");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_scrolls_at_the_edge_and_exits_on_fold(cx: &mut TestAppContext) {
    let fixture = open_lane(cx, &"line\n".repeat(100), true).await;
    let end = cx
        .update_window(fixture.handle, |_, window, cx| {
            let first = lane(window, 3);
            let bounds = window.find("review-patch").bounds();
            let end = point(first.x, bounds.bottom() - px(6.));
            pointer_move(window, first, None, cx);
            pointer_down(window, first, cx);
            pointer_move(window, end, Some(MouseButton::Left), cx);
            window.render_frame(cx);
            let before = fixture.view.read(cx).comment_preview().unwrap().end();
            (end, before)
        })
        .unwrap();
    for _ in 0..4 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        let after = fixture.view.read(cx).comment_preview().unwrap().end();
        assert!(
            after > end.1,
            "a stationary pointer should extend the preview: {} → {after}",
            end.1
        );
        fixture.view.update(cx, |app, cx| {
            app.diff_pane
                .expanded_diffs
                .remove(&(fixture.checkout.clone(), "change.txt".to_owned()));
            cx.notify();
        });
        window.render_frame(cx);
        pointer_up(window, end.0, cx);
        window.render_frame(cx);
        let app = fixture.view.read(cx);
        assert!(app.review.composer.is_none());
        assert!(app.comment_preview().is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_both_directions_resize_cancel_and_save(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    use gpui_kit::Focusable;
    let fixture = open_lane(cx, "one\ntwo\nthree\nfour\nfive\nsix\n", false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("untouched".into()));
        let code = window.within(("new", 1usize)).find("source").bounds();
        let marker = window.find(("review-new", 2usize)).bounds();
        assert!(marker.right() <= code.left());
        assert_eq!(
            marker.size.width, code.size.height,
            "the lane reserves one row height"
        );
        assert_eq!(marker.size.width, marker.size.height);
        for (a, b) in [(2, 5), (5, 2)] {
            let from = lane(window, a);
            let mut to = lane(window, b);
            to.x = code.left() + px(4.);
            pointer_move(window, from, None, cx);
            pointer_down(window, from, cx);
            window.render_frame(cx);
            pointer_move(window, to, Some(MouseButton::Left), cx);
            window.render_frame(cx);
            assert!(window.try_find("review-composer-card").is_none());
            assert_eq!(
                fixture.view.read(cx).comment_preview(),
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 2, 5))
            );
            assert_eq!(
                window.find("review-range-preview").label(),
                Some("new lines 2–5")
            );
            assert_eq!(window.within(("new", 1usize)).find("source").bounds(), code);
            pointer_up(window, to, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("review-composer-range").label(),
                Some("new lines 2–5")
            );
            let input = fixture
                .view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .input
                .clone();
            assert!(input.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(
                window
                    .within(("new", 1usize))
                    .find("source")
                    .bounds()
                    .left(),
                code.left()
            );
            if a == 2 {
                window.press("escape", cx);
                window.render_frame(cx);
                assert!(fixture.view.read(cx).review.composer.is_none());
            }
        }
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| input.set_value("Keep this", window, cx));
        window.press("left", cx);
        window.render_frame(cx);
        let caret = input.read(cx).cursor();
        let card = window.find("review-composer-card").bounds();
        for (a, b) in [(2, 1), (5, 4), (4, 1), (1, 4)] {
            let (from, to) = (lane(window, a), lane(window, b));
            drag_pointer(window, from, to, cx);
            window.render_frame(cx);
            let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
            assert_eq!(draft.input.entity_id(), input.entity_id());
            assert_eq!(input.read(cx).value().as_str(), "Keep this");
            assert_eq!(input.read(cx).cursor(), caret);
            assert!(input.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(
                (draft.line_start, draft.line_end),
                (1, if a == 2 { 5 } else { b })
            );
            assert_eq!(
                window.find("review-composer-card").bounds().origin,
                card.origin
            );
        }
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("untouched")
        );
        assert_eq!(
            fixture
                .view
                .read(cx)
                .review
                .notes_for(&fixture.checkout, None),
            0
        );
        window.click("save-review-note", cx);
        window.render_frame(cx);
        let note = fixture.view.read(cx).review.notes[&fixture.checkout][0].clone();
        assert_eq!((note.line_start, note.line_end), (1, Some(4)));
        assert_eq!(note.code, "one\ntwo\nthree\nfour");
        assert_eq!(
            note.code_hash,
            muster_core::review::review_anchor_hash(&note.code)
        );
        fixture
            .view
            .update(cx, |app, cx| app.edit_review_note(&note.id, window, cx));
        window.render_frame(cx);
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        window.click("review-start-down", cx);
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        window.click("collapse-review-note", cx);
        window.render_frame(cx);
        assert!(window.find("resume-review-note").visible());
        assert_eq!(
            fixture.view.read(cx).review.notes[&fixture.checkout][0],
            note
        );
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new lines 2–4")
        );
        window.click("cancel-review-note", cx);
        window.render_frame(cx);
        assert_eq!(
            fixture.view.read(cx).review.notes[&fixture.checkout][0],
            note
        );
        assert_eq!(
            fixture.view.read(cx).review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 4))
        );
        window.click(format!("edit-review-{}", note.id), cx);
        window.render_frame(cx);
        let (from, to) = (lane(window, 4), lane(window, 3));
        drag_pointer(window, from, to, cx);
        window.render_frame(cx);
        window.click("save-review-note", cx);
        window.render_frame(cx);
        let notes = &fixture.view.read(cx).review.notes[&fixture.checkout];
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, note.id);
        assert_eq!(notes[0].code, "one\ntwo\nthree");
        assert_eq!(
            notes[0].code_hash,
            muster_core::review::review_anchor_hash(&notes[0].code)
        );
        assert_eq!(notes[0].line_end, Some(3));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_preserves_both_sides_across_a_large_replacement(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
    let fixture = open_git(cx);
    let path = fixture.root.join("change.txt");
    std::fs::write(&path, "old\n".repeat(620)).unwrap();
    commit_all(&fixture.root, "original");
    std::fs::write(&path, "new\n".repeat(650)).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        for (side, row, name) in [
            (DiffSide::Original, 520, "review-old"),
            (DiffSide::Modified, 470, "review-new"),
            (DiffSide::Original, 616, "review-old"),
        ] {
            state.update(cx, |diff, cx| {
                diff.scroll_to_line(DiffLinePosition::new("change.txt", side, row), cx)
            });
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.find((name, row + 2)).visible());
        }
        let end_old = window.find(("review-old", 620usize)).bounds();
        let start_new = window.find(("review-new", 1usize)).bounds();
        assert!(end_old.bottom() <= start_new.top());
        let (from, to) = (end_old.center(), start_new.center());
        drag_pointer(window, from, to, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        let other = window.find(("review-old", 618usize)).bounds().center();
        drag_pointer(window, from, other, cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.code, "old\nold\nold");
        assert_eq!(draft.side, muster_core::review::ReviewSide::Old);
        assert_eq!((draft.line_start, draft.line_end), (618, 620));
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_endpoint_help_stays_inside_the_window_and_hides_on_drag(
    cx: &mut TestAppContext,
) {
    let fixture = open_lane(cx, "one\ntwo\nthree\nfour\nfive\n", false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        drag_pointer(window, lane(window, 2), lane(window, 4), cx);
        window.render_frame(cx);
        pointer_move(window, lane(window, 2), None, cx);
    })
    .unwrap();
    cx.executor().advance_clock(crate::tooltip::SHOW_DELAY);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find("tooltip").bounds();
        let size = window.viewport_size();
        assert!(
            bounds.left() >= px(0.)
                && bounds.top() >= px(0.)
                && bounds.right() <= size.width
                && bounds.bottom() <= size.height,
            "{bounds:?}"
        );
        pointer_down(window, lane(window, 2), cx);
        pointer_move(window, lane(window, 1), Some(MouseButton::Left), cx);
    })
    .unwrap();
    cx.executor().advance_clock(crate::tooltip::SHOW_DELAY);
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("tooltip").is_none());
        pointer_up(window, lane(window, 1), cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new lines 1–4")
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_inner_click_moves_the_nearest_endpoint(cx: &mut TestAppContext) {
    let fixture = open_lane(
        cx,
        "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n",
        false,
    )
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        drag_pointer(window, lane(window, 2), lane(window, 8), cx);
        window.render_frame(cx);
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("Keep the range", window, cx)
        });
        window.press("left", cx);
        let caret = input.read(cx).cursor();
        for (line, start, end) in [(7usize, 2, 7), (3, 3, 7), (5, 5, 7)] {
            window.click(("review-new", line), cx);
            window.render_frame(cx);
            let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
            assert_eq!((draft.line_start, draft.line_end), (start, end));
            assert_eq!(draft.input.read(cx).cursor(), caret);
        }
        // Crossing an endpoint must not swap the handles or overwrite the draft.
        for (from, to) in [(5, 8), (7, 4)] {
            drag_pointer(window, lane(window, from), lane(window, to), cx);
            window.render_frame(cx);
            let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
            assert_eq!((draft.line_start, draft.line_end), (5, 7));
            assert_eq!(draft.code, "five\nsix\nseven");
        }
        window.click("save-review-note", cx);
        let saved = &fixture.view.read(cx).review.notes[&fixture.checkout][0];
        assert_eq!(saved.code, "five\nsix\nseven");
        assert_eq!(
            saved.code_hash,
            muster_core::review::review_anchor_hash(&saved.code)
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_add_below_and_live_resize_keep_input_and_committed_span(
    cx: &mut TestAppContext,
) {
    let fixture = open_lane(cx, "one\ntwo\nthree\nfour\nfive\n", false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.click(("review-new", 2usize), cx);
        window.render_frame(cx);
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("Keep this text", window, cx)
        });
        window.render_frame(cx);
        let card = window.find("review-composer-card").bounds();
        window.click(("review-new", 4usize), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new lines 2–4")
        );
        let (from, to) = (lane(window, 4), lane(window, 5));
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new lines 2–5")
        );
        assert_eq!(window.find("review-composer-card").bounds(), card);
        assert_eq!(
            fixture.view.read(cx).review.composer.as_ref().unwrap().code,
            "two\nthree\nfour"
        );
        window.press("escape", cx);
        pointer_up(window, to, cx);
        window.render_frame(cx);
        assert!(window.try_find("review-range-preview").is_none());
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new lines 2–4")
        );
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.input.entity_id(), input.entity_id());
        assert_eq!(draft.input.read(cx).value().as_str(), "Keep this text");
        assert_eq!(draft.code, "two\nthree\nfour");
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn clipboard_round_trip_from_diff_to_editor_preserves_source_only(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    // Selecting three complete lines includes the third line's terminator.
    let source = "    café 界\n\n\te\u{301}🙂\n";
    let fixture = open_lane(cx, &format!("{source}end\n"), false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        state.update(cx, |state, cx| {
            state.set_selected_lines(
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 3)),
                cx,
            )
        });
        window.render_frame(cx);
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(source)
        );
        window.click("diff-open-source-change.txt", cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "copy-document-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("secondary-a", cx);
        window.press("secondary-v", cx);
        window.render_frame(cx);
        assert_eq!(editor_text(&fixture, cx), source);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("sentinel".into()));
        window.press("secondary-a", cx);
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(source)
        );
    })
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("change.txt")).unwrap(),
        format!("{source}end\n")
    );
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_keyboard_selection_requires_explicit_add(cx: &mut TestAppContext) {
    let fixture = open_lane(cx, "one\ntwo\nthree\nfour\n", false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        window.press("shift-down", cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        assert!(state.read(cx).selected_lines().is_some());
        window.press("alt-enter", cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.line_start, 1);
        let end = draft.line_end;
        assert!(window.try_find("review-start-up").is_none());
        window.press("ctrl-alt-shift-down", cx);
        window.render_frame(cx);
        window.press("ctrl-alt-down", cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!((draft.line_start, draft.line_end), (2, end + 1));
        assert_eq!(state.read(cx).selected_lines().unwrap().start(), 1);
        let input = draft.input.clone();
        input.update(cx, |input, cx| input.set_value("a", window, cx));
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(input.read(cx).value().contains('\n'));
        assert!(fixture.view.read(cx).review.composer.is_some());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_all_changes_cancel_and_refresh_keep_draft(cx: &mut TestAppContext) {
    let fixture = open_lane(cx, "one\ntwo\nthree\nfour\n", true).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        let (start, end) = (lane(window, 2), lane(window, 4));
        pointer_move(window, start, None, cx);
        pointer_down(window, start, cx);
        pointer_move(window, end, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).comment_preview().is_some());
        window.press("escape", cx);
        pointer_up(window, end, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        drag_pointer(window, start, point(px(1.), px(1.)), cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        window.click(("review-new", 2usize), cx);
        window.render_frame(cx);
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| input.set_value("keep typing", window, cx));
        window.render_frame(cx);
        let (from, to) = (lane(window, 2), lane(window, 1));
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).comment_preview().is_some());
        window.press("escape", cx);
        pointer_up(window, to, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).comment_preview().is_none());
        assert_eq!(
            fixture.view.read(cx).review.composer.as_ref().unwrap().code,
            "two"
        );
        pointer_down(window, from, cx);
        pointer_move(window, to, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).comment_preview().is_some());
        fixture.view.update(cx, |app, cx| {
            let diff = app
                .files_panel
                .git_diff
                .get_mut(&(fixture.checkout.clone(), "change.txt".into()))
                .unwrap();
            diff.revision.push_str("-updated");
            diff.patch = diff.patch.replace("two", "other");
            cx.notify();
        });
        window.render_frame(cx);
        pointer_up(window, to, cx);
        window.render_frame(cx);
        assert_eq!(window.find("save-review-note").disabled(), Some(true));
        window.click("collapse-review-note", cx);
        window.render_frame(cx);
        assert!(window
            .find("resume-review-note")
            .label()
            .unwrap()
            .contains("Outdated draft"));
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        assert_eq!(window.find("save-review-note").disabled(), Some(true));
        fixture.view.update(cx, |app, cx| {
            app.save_review_note(cx);
            assert!(app.comment_preview().is_none());
            let draft = app.review.composer.as_ref().unwrap();
            assert_eq!(draft.code, "two");
            assert_eq!(draft.input.read(cx).value().as_str(), "keep typing");
            assert_eq!(draft.input.entity_id(), input.entity_id());
            assert_eq!(app.review.notes_for(&fixture.checkout, None), 0);
        });
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn comment_lane_wrapped_source_keeps_tabs_unicode_and_newlines(cx: &mut TestAppContext) {
    let first = format!("\tlet β = {};", "long_value + ".repeat(14));
    let second = "\tδ.trim()";
    let fixture = open_lane(cx, &format!("{first}\n{second}\nlast\n"), false).await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let a = window.within(("new", 0usize)).find("source").bounds();
        let b = window.within(("new", 1usize)).find("source").bounds();
        assert!(a.size.height > b.size.height);
        let from = point(a.left() + px(1.), a.top() + px(6.));
        let marker = lane(window, 2);
        pointer_move(window, from, None, cx);
        pointer_down(window, from, cx);
        pointer_move(window, marker, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).comment_preview().is_none());
        // The view can reflow under a held pointer as more runs are measured.
        let after = window.within(("new", 1usize)).find("source").bounds();
        let destination = point(after.right() - px(3.), after.center().y);
        pointer_move(window, destination, Some(MouseButton::Left), cx);
        pointer_up(window, destination, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(format!("{first}\n{second}"))
        );
        let (from, to) = (lane(window, 2), lane(window, 1));
        drag_pointer(window, from, to, cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.code, format!("{first}\n{second}"));
        assert_eq!(draft.line_end, 2);
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn diff_code_can_be_selected_and_copied_while_a_note_is_marked(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    use gpui_kit::{MouseButton, VisualTestContext};
    let fixture = open_git(cx);
    std::fs::write(
        fixture.root.join("change.txt"),
        "selection_text\nanother_line\n",
    )
    .unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    assert!(draw_until(&fixture, cx, "copy-diff-path"));
    let start = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let state = fixture
                .view
                .read(cx)
                .diff_pane
                .diff_view
                .as_ref()
                .unwrap()
                .state
                .clone();
            window.press("secondary-a", cx);
            assert_eq!(
                state.read(cx).selected_text(cx),
                "selection_text\nanother_line\n"
            );
            assert!(fixture.view.read(cx).review.composer.is_none());
            window.render_frame(cx);
            window
                .within(("new", 1usize))
                .click(("review-new", 2usize), cx);
            assert!(
                fixture.view.read(cx).review.composer.is_some(),
                "the + still opens a note"
            );
            window.render_frame(cx);
            assert_eq!(
                state.read(cx).selected_text(cx),
                "selection_text\nanother_line\n"
            );
            let bounds = window.within(("new", 0usize)).find("source").bounds();
            let add = window
                .within(("new", 0usize))
                .find(("review-new", 1usize))
                .bounds();
            assert!(
                add.right() <= bounds.left(),
                "the note button must stay outside source text: {add:?} {bounds:?}"
            );
            point(bounds.left() + px(1.), bounds.top() + px(8.))
        })
        .unwrap();
    {
        let mut visual = VisualTestContext::from_window(fixture.handle, cx);
        visual.simulate_mouse_move(start, None, Default::default());
        visual.simulate_mouse_down(start, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            start + point(px(75.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.simulate_mouse_up(
            start + point(px(75.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let state = fixture
            .view
            .read(cx)
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .clone();
        let selected = state.read(cx).selected_text(cx);
        assert!(
            !selected.is_empty() && "selection_text".starts_with(&selected),
            "the selection includes the first character: {selected:?}"
        );
        assert!(
            !selected.contains("another_line"),
            "the note's mark must not replace the text selection: {selected:?}"
        );
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(selected.clone())
        );
        window.click(("review-new", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(state.read(cx).selected_text(cx), selected);
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        window.click("review-start-down", cx);
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert_eq!(state.read(cx).selected_text(cx), selected);
        gpui_kit::base::TextSelection::clear(window, cx);
        window.render_frame(cx);
        assert!(state.read(cx).selected_lines().is_none());
        assert_eq!(
            fixture.view.read(cx).review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Modified, 2, 2))
        );
    })
    .unwrap();
    close(&fixture, cx);
}

/// The path the diff's title names is a path somebody pastes somewhere else, so
/// the icon beside it puts that very path on the clipboard.
#[gpui_kit::test]
async fn the_diff_title_copies_the_path_it_names(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    assert!(draw_until(&fixture, cx, "copy-diff-path"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "something else".to_owned(),
        ));
        window.click("copy-diff-path", cx);
        assert_eq!(
            cx.read_from_clipboard().map(|item| item.text()),
            Some(Some("change.txt".to_owned())),
            "the icon beside the path is what puts it on the clipboard"
        );
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert_eq!(
            app.interaction.toasts.latest_info(),
            Some("Path copied to clipboard")
        )
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.right_click("review-title", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.within("items").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text(),
            fixture
                .view
                .read(cx)
                .document_copy_path(&fixture.checkout, "change.txt")
        );
    })
    .unwrap();
    // All changes offers a per-file copy button instead of one in the toolbar.
    fixture
        .view
        .update(cx, |app, cx| app.open_changes(&fixture.checkout, None, cx));
    assert!(!draw_until(&fixture, cx, "copy-diff-path"));
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_composer_shows_platform_save_shortcut(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};

    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;

    let expected_hint = if cfg!(target_os = "macos") {
        "Cmd+Return to save"
    } else {
        "Ctrl+Return to save"
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                window,
                cx,
            )
        });
        window.render_frame(cx);
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let card = window.find("review-composer-card").bounds();
        let patch = window.find("review-toolbar").bounds();
        for id in [
            "review-composer-range",
            "review-insert-suggestion",
            "cancel-review-note",
            "save-review-note",
        ] {
            let control = window.find(id).bounds();
            assert!(control.left() >= patch.left() && control.right() <= patch.right());
            assert!(control.top() >= card.top() && control.bottom() <= card.bottom());
        }
        assert!(window.try_find("review-draft-hint").is_none());
        assert!(
            window
                .find("review-composer-save-shortcut")
                .bounds()
                .right()
                <= window.find("save-review-note").bounds().left()
        );
        assert_eq!(
            window.find("review-composer-save-shortcut").label(),
            Some(expected_hint),
        );
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_composer_keeps_text_while_widening_and_escape_cancels(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        // The `+` is a control on a drawn diff, so the diff is on screen before a
        // note opens: the lines the note covers are washed in that view.
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                window,
                cx,
            )
        });
        window.render_frame(cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "save-review-note"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // Three lines fit at rest without expanding to the six-line maximum.
        let card = window.find("review-composer-card").bounds();
        assert!(
            (px(110.)..=px(144.)).contains(&card.size.height),
            "{card:?}"
        );
        assert!(card.size.width <= px(680.));
        assert!(window.find("save-review-note").bounds().size.height <= px(24.));
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        for id in [
            "review-start-up",
            "review-start-down",
            "review-end-up",
            "review-end-down",
        ] {
            let button = window.find(id).bounds();
            assert!(
                button.size.height <= px(24.) && button.size.width <= px(24.),
                "{button:?}"
            );
        }
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("review-start-up").is_none());
        fixture.view.read_with(cx, |app, cx| {
            let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
            assert!(state.read(cx).selected_lines().is_none());
            assert_eq!(
                app.review_selection_range(),
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3))
            );
        });
        // An empty note is not a note: saving it is refused, and refusing it
        // leaves the draft and the lines it covers alone.
        window.click("save-review-note", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, _| {
        assert!(app.review.composer.is_some());
        assert!(app
            .review
            .notes
            .get(&fixture.checkout)
            .is_none_or(Vec::is_empty));
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("Keep this comment", window, cx)
        });
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.find("resume-review-note").visible());
        window.click(("review-new", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(
            fixture
                .view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .line_start,
            3
        );
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        let card = window.find("review-composer-card").bounds();
        // A `+` clicked above the note being written says where its range starts
        // rather than opening another one: the draft is about the same change,
        // so what has been written stays written.
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 1, 1),
                window,
                cx,
            )
        });
        fixture.view.read_with(cx, |app, cx| {
            let composer = app.review.composer.as_ref().unwrap();
            assert_eq!(
                composer.input.read(cx).value().as_str(),
                "Keep this comment"
            );
            assert_eq!(composer.code, "one\ntwo\nthree");
            assert_eq!((composer.line_start, composer.line_end), (1, 3));
        });
        window.render_frame(cx);
        // The box hangs on the line the `+` was clicked on, so choosing another
        // start moves the wash over the lines instead of dragging the box up the
        // diff and away from the caret. A range says one sentence more about
        // itself, so the card may grow downward; where it *is* cannot change.
        let widened = window.find("review-composer-card").bounds();
        assert_eq!(widened.origin, card.origin);
        assert!(
            widened.size.height >= card.size.height,
            "{widened:?} vs {card:?}"
        );
        fixture.view.read_with(cx, |app, cx| {
            let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
            assert!(state.read(cx).selected_lines().is_none());
            assert_eq!(
                app.review_selection_range(),
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 3))
            );
        });
        window.click("save-review-note", cx);
        // A saved note leaves its lines washed on the diff: the mark is what
        // says which lines the comment is about.
        fixture.view.read_with(cx, |app, cx| {
            let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
            assert!(state.read(cx).selected_lines().is_none());
            assert_eq!(
                app.review_selection_range(),
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 3))
            );
        });
        let note_id = fixture.view.update(cx, |app, cx| {
            let note = &mut app.review.notes.get_mut(&fixture.checkout).unwrap()[0];
            assert_eq!(note.code, "one\ntwo\nthree");
            assert_eq!((note.line_start, note.line_end), (1, Some(3)));
            note.outdated = true;
            note.code_hash = "accepted-anchor".into();
            let id = note.id.clone();
            app.edit_review_note(&id, window, cx);
            id
        });
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("Edited comment", window, cx)
        });
        // ⌘↵ finishes the note being edited, and is stopped before the input's own
        // Return, so the saved text carries no newline of its own.
        let host = if cfg!(target_os = "macos") {
            gpui_kit::OperatingSystem::Mac
        } else {
            gpui_kit::OperatingSystem::Linux
        };
        window.dispatch_keystroke(
            gpui_kit::Keystroke::parse_with_os("secondary-enter", host).unwrap(),
            cx,
        );
        fixture.view.update(cx, |app, cx| {
            let note = &app.review.notes[&fixture.checkout][0];
            assert!(
                note.outdated,
                "editing prose must not accept a drifted anchor"
            );
            assert_eq!(note.code_hash, "accepted-anchor");
            assert_eq!(note.content, "Edited comment".into());
            app.edit_review_note(&note_id, window, cx);
        });
        // A note being edited marks the lines it was saved against.
        fixture.view.read_with(cx, |app, cx| {
            let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
            assert!(state.read(cx).selected_lines().is_none());
            assert_eq!(
                app.review_selection_range(),
                Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 3))
            );
        });
        window.render_frame(cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        assert!(app.review.composer.is_none());
        // A cancelled draft gives the mark back to the note it came from: the
        // note that was applied last still says which lines it is about.
        let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
        assert!(state.read(cx).selected_lines().is_none());
        assert_eq!(
            app.review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Modified, 1, 3)),
            "a cancelled draft leaves the applied note's lines marked"
        );
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn reopening_a_diff_reveals_and_focuses_its_draft(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    use gpui_kit::Focusable;

    let fixture = open_git(cx);
    let path = "change.txt";
    let key = (fixture.checkout.clone(), path.to_owned());
    std::fs::write(fixture.root.join(path), "new line\n".repeat(150)).unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some(path.into()), cx);
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new(path, DiffSide::Modified, 100, 100),
                window,
                cx,
            );
            let input = app.review.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("Still writing", window, cx));
        });
        window.render_frame(cx);
        window.click("close-diff", cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).diff_pane.open_diff.is_none());
        fixture.view.update(cx, |app, cx| {
            app.request_open_changes(&fixture.checkout, None, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&key)
    })
    .await;
    assert!(draw_until(&fixture, cx, "review-composer-card"));
    let (original, caret) = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let composer = fixture.view.read(cx).review.composer.as_ref().unwrap();
            assert_eq!(composer.input.read(cx).value().as_str(), "Still writing");
            assert!(composer.input.read(cx).focus_handle(cx).is_focused(window));
            let input = composer.input.clone();
            window.press("left", cx);
            let caret = input.read(cx).cursor();
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(window.try_find("review-composer-card").is_none());
            assert!(window.find("resume-review-note").visible());
            let app = fixture.view.read(cx);
            assert_eq!(app.review.notes_for(&fixture.checkout, None), 0);
            assert!(app
                .diff_pane
                .diff_view
                .as_ref()
                .unwrap()
                .state
                .read(cx)
                .focus_handle(cx)
                .is_focused(window));
            window.press("home", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            window.press("alt-enter", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.find("review-composer-card").visible());
            assert!(input.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(input.read(cx).cursor(), caret);
            window.click("collapse-review-note", cx);
            window.render_frame(cx);
            window.click("close-diff", cx);
            window.render_frame(cx);
            fixture.view.update(cx, |app, cx| {
                app.request_open_changes(&fixture.checkout, Some(path.into()), window, cx);
            });
            (input.entity_id(), caret)
        })
        .unwrap();
    assert!(draw_until(&fixture, cx, "resume-review-note"));
    cx.update_window(fixture.handle, |_, window, cx| {
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        assert_eq!(input.entity_id(), original);
        assert!(!input.read(cx).focus_handle(cx).is_focused(window));
        window.click("resume-review-note", cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!(draft.line_start, 100);
        assert_eq!(input.read(cx).cursor(), caret);
        assert_eq!(input.read(cx).value().as_str(), "Still writing");
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
        window.click("cancel-review-note", cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

/// Copy leaves the note editable, and the cross still asks before deleting it.
#[gpui_kit::test]
async fn a_saved_note_can_be_copied_edited_and_deleted_from_its_header(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                window,
                cx,
            )
        });
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("Keep this comment", window, cx)
        });
        window.render_frame(cx);
        window.click("save-review-note", cx);
    })
    .unwrap();
    // A saved note leaves its lines washed on the diff: the mark is what says
    // which lines the comment is about.
    fixture.view.read_with(cx, |app, cx| {
        let state = &app.diff_pane.diff_view.as_ref().unwrap().state;
        assert!(state.read(cx).selected_lines().is_none());
        assert_eq!(
            app.review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3))
        );
    });
    let note_id = fixture.view.read_with(cx, |app, _| {
        app.review
            .notes
            .get(&fixture.checkout)
            .and_then(|notes| notes.first())
            .expect("a saved note")
            .id
            .clone()
    });
    let card = format!("review-card-{note_id}");
    let edit = format!("edit-review-{note_id}");
    let copy = format!("copy-review-{note_id}");
    let delete = format!("delete-review-{note_id}");
    assert!(draw_until(&fixture, cx, &edit));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        // All three are icons: a name instead of a word, on the card's own header row
        // rather than in a row of their own below the note.
        let header = window.find(card.clone()).bounds();
        for (id, name) in [
            (edit.clone(), "Edit this note"),
            (copy.clone(), "Copy this note as Markdown"),
            (delete.clone(), "Delete this note"),
        ] {
            let icon = window.find(id.clone());
            // An icon is named rather than worded: the name is what a screen reader
            // is given and what the tooltip says, and the control itself is a
            // small square rather than a word with padding around it.
            assert_eq!(icon.label(), Some(name));
            let bounds = icon.bounds();
            assert!(
                bounds.size.width <= px(28.) && bounds.size.height <= px(28.),
                "{id} is a square: {bounds:?}"
            );
            assert!(bounds.right() <= header.right() && bounds.top() >= header.top());
        }
        let bounds = window.find(copy.clone()).bounds();
        assert!(bounds.left() > window.find(edit.clone()).bounds().right());
        assert!(window.find(delete.clone()).bounds().left() > bounds.right());
        window.click(copy, cx);
        let note = &fixture.view.read(cx).review.notes[&fixture.checkout][0];
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            muster_core::review::build_note_markdown(note, crate::document::syntax_language)
        );
        window.click(edit, cx);
        window.render_frame(cx);
        assert!(window.try_find("review-composer-card").is_some());
        assert!(window.try_find(card.clone()).is_none());
        assert!(window.find("review-draft-hint").visible());
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        let composer = app.review.composer.as_ref().expect("the same composer");
        assert_eq!(composer.editing_id.as_deref(), Some(note_id.as_str()));
        assert_eq!(
            composer.input.read(cx).value().as_str(),
            "Keep this comment"
        );
        assert!(composer.current(app), "the saved range is still editable");
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
        window.render_frame(cx);
        window.click(delete.clone(), cx);
        window.render_frame(cx);
        assert!(window.try_find("confirm-delete-review-note").is_some());
        window.click("cancel-delete-review-note", cx);
        window.render_frame(cx);
        assert!(window.try_find("confirm-delete-review-note").is_none());
        window.click(delete, cx);
        window.render_frame(cx);
        window.click("confirm-delete-review-note", cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        assert!(
            app.review
                .notes
                .get(&fixture.checkout)
                .is_none_or(Vec::is_empty),
            "a cross that was not answered leaves the note alone, and an answered one removes it"
        );
        // A note that is gone takes its lines with it: the mark belongs to the
        // note, so a note that is not there owns nothing.
        assert!(
            app.review_selection_range().is_none(),
            "a deleted note leaves no mark"
        );
        assert!(app
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .selected_lines()
            .is_none());
    });
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn review_endpoint_controls_move_both_ends_without_touching_text(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        // The `+` is a control on a drawn diff, so the diff is on screen before
        // the note opens: the lines it covers are washed in that view.
        window.render_frame(cx);
        fixture.view.update(cx, |app, cx| {
            app.begin_review_note(
                &DiffLineRange::new("change.txt", DiffSide::Modified, 3, 3),
                window,
                cx,
            )
        });
        window.render_frame(cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-composer-range"));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("review-range-start").is_none());
        assert!(window.try_find("review-start-up").is_none());
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-start-up").label(),
            Some("Move comment start up")
        );
        let first = window.find("review-start-down").bounds();
        let last = window.find("review-end-down").bounds();
        assert_eq!(first.left(), last.left());
        assert!(first.bottom() <= last.top());
        let card = window.find("review-composer-card").bounds();
        let save = window.find("save-review-note").bounds();
        let cancel = window.find("cancel-review-note").bounds();
        assert!(cancel.right() <= save.left());
        assert!(card.right() - save.right() <= px(12.));
        window.click("review-start-up", cx);
        window.render_frame(cx);
        window.click("review-end-up", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("new line 2")
        );
        window.click("review-end-down", cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        let composer = app.review.composer.as_ref().unwrap();
        assert_eq!((composer.line_start, composer.line_end), (2, 3));
        assert_eq!(composer.code, "two\nthree");
        assert!(app
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .selected_lines()
            .is_none());
        assert_eq!(
            app.review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Modified, 2, 3))
        );
    });
    close(&fixture, cx);
}

/// A note can be written about a line the change removed, not only about one it
/// added: the `−` side is a side, and the range moves there the same way.
#[gpui_kit::test]
async fn a_note_can_cover_lines_the_change_removed(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    commit_all(&fixture.root, "base");
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nTHREE\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        // The `+` is a control on a drawn diff, so the diff is on screen before
        // the note opens: the lines it covers are washed in that view.
        window.render_frame(cx);
        window.click(("review-old", 3usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-composer-range"));
    let clicked_anchor_y = cx
        .update_window(fixture.handle, |_, window, cx| {
            let input = fixture
                .view
                .read(cx)
                .review
                .composer
                .as_ref()
                .unwrap()
                .input
                .clone();
            input.update(cx, |input, cx| {
                input.set_value("this line goes away", window, cx)
            });
            window.render_frame(cx);
            // The three-line editor and saved card have different heights.
            // Their top edges must stay anchored to the same source row.
            let clicked_anchor_y = window.find("review-composer-card").bounds().top();
            // The removed line above it is a start this note may be widened to, and
            // widening says the removed side rather than the added one.
            window.click("review-composer-range", cx);
            window.render_frame(cx);
            window.click("review-start-up", cx);
            window.render_frame(cx);
            assert!(
                (window.find("review-composer-card").bounds().top() - clicked_anchor_y).abs()
                    <= px(2.),
                "changing the range start must not move the composer off the clicked -3 line"
            );
            clicked_anchor_y
        })
        .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        let composer = app.review.composer.as_ref().unwrap();
        assert_eq!(composer.side, muster_core::review::ReviewSide::Old);
        assert_eq!((composer.line_start, composer.line_end), (2, 3));
        assert_eq!(composer.code, "two\nthree");
        assert!(app
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .selected_lines()
            .is_none());
        assert_eq!(
            app.review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Original, 2, 3))
        );
        // And the note is saved against the removed side, which is what the
        // export writes for it.
    });
    fixture.view.update(cx, |app, cx| app.save_review_note(cx));
    let saved_anchor_y = cx
        .update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let note_id = fixture.view.read_with(cx, |app, _| {
                app.review.notes[&fixture.checkout][0].id.clone()
            });
            window.find(format!("review-card-{note_id}")).bounds().top()
        })
        .unwrap();
    assert!(
        (saved_anchor_y - clicked_anchor_y).abs() <= px(2.),
        "the saved note stays at the clicked -3 line, not its selected -2 start: {saved_anchor_y:?} vs {clicked_anchor_y:?}"
    );
    fixture.view.read_with(cx, |app, _| {
        let note = &app.review.notes[&fixture.checkout][0];
        assert_eq!(note.side, muster_core::review::ReviewSide::Old);
        assert_eq!((note.line_start, note.line_end), (2, Some(3)));
        assert_eq!(note.code, "two\nthree");
        assert_eq!(note.content, "this line goes away".into());
    });
    close(&fixture, cx);
}

/// A note opened on a line the change added may still start on a line it removed
/// above it: the removal is part of the same change, so the range covers it and
/// the note is saved against the side the start is on.
#[gpui_kit::test]
async fn a_note_on_an_added_line_may_start_on_a_removed_one_above_it(cx: &mut TestAppContext) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("change.txt"), "one\ntwo\nthree\n").unwrap();
    commit_all(&fixture.root, "base");
    std::fs::write(fixture.root.join("change.txt"), "one\nTWO\nTHREE\n").unwrap();
    fixture.view.update(cx, |app, cx| {
        app.open_changes(&fixture.checkout, Some("change.txt".into()), cx)
    });
    cx.wait_for(fixture.handle, Duration::from_secs(20), |_, cx| {
        fixture
            .view
            .read(cx)
            .files_panel
            .git_diff
            .contains_key(&(fixture.checkout.clone(), "change.txt".into()))
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let old = window.find(("review-old", 2usize)).bounds().center();
        let new = lane(window, 3);
        pointer_move(window, old, None, cx);
        pointer_down(window, old, cx);
        pointer_move(window, new, Some(MouseButton::Left), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-range-preview").label(),
            Some(crate::review::range::OTHER_SIDE)
        );
        pointer_up(window, new, cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).review.composer.is_none());
        let old_end = window.find(("review-old", 3usize)).bounds().center();
        drag_pointer(window, old_end, old, cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("old lines 2–3")
        );
        window.press("escape", cx);
        window.render_frame(cx);
        window.click(("review-new", 3usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(draw_until(&fixture, cx, "review-composer-range"));
    cx.update_window(fixture.handle, |_, window, cx| {
        let input = fixture
            .view
            .read(cx)
            .review
            .composer
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| {
            input.set_value("this line replaces two", window, cx)
        });
        // Dragging a handle or nudging it must not retarget the entire
        // draft to the removed block. Clicking that block is intentional.
        window.click(("review-new", 2usize), cx);
        window.render_frame(cx);
        let start = lane(window, 2);
        let old = window.find(("review-old", 2usize)).bounds().center();
        pointer_move(window, start, None, cx);
        pointer_down(window, start, cx);
        pointer_move(window, old, Some(MouseButton::Left), cx);
        assert_eq!(
            window.find("review-range-preview").label(),
            Some(crate::review::range::OTHER_SIDE)
        );
        pointer_up(window, old, cx);
        window.render_frame(cx);
        window.press("ctrl-alt-up", cx);
        window.render_frame(cx);
        let draft = fixture.view.read(cx).review.composer.as_ref().unwrap();
        assert_eq!((draft.line_start, draft.line_end), (2, 3));
        assert_eq!(draft.side, muster_core::review::ReviewSide::New);
        assert_eq!(draft.code, "TWO\nTHREE");
        window.click("review-composer-range", cx);
        window.render_frame(cx);
        assert_eq!(window.find("review-start-up").disabled(), Some(true));
        window.press("escape", cx);
        window.render_frame(cx);
        window
            .within(("old", 1usize))
            .click(("review-old", 2usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    fixture.view.read_with(cx, |app, cx| {
        let composer = app.review.composer.as_ref().unwrap();
        assert_eq!(composer.side, muster_core::review::ReviewSide::Old);
        assert_eq!((composer.line_start, composer.line_end), (2, 3));
        assert_eq!(composer.code, "two\nthree");
        // The card does not travel with the range: the comment is still being
        // written where it was opened.
        assert_eq!(composer.anchor, (muster_core::review::ReviewSide::New, 3));
        assert!(app
            .diff_pane
            .diff_view
            .as_ref()
            .unwrap()
            .state
            .read(cx)
            .selected_lines()
            .is_none());
        assert_eq!(
            app.review_selection_range(),
            Some(DiffLineRange::new("change.txt", DiffSide::Original, 2, 3))
        );
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("review-composer-range").label(),
            Some("old lines 2–3")
        );
    })
    .unwrap();
    fixture.view.update(cx, |app, cx| app.save_review_note(cx));
    fixture.view.read_with(cx, |app, _| {
        let note = &app.review.notes[&fixture.checkout][0];
        assert_eq!(note.side, muster_core::review::ReviewSide::Old);
        assert_eq!((note.line_start, note.line_end), (2, Some(3)));
        assert_eq!(note.code, "two\nthree");
    });
    close(&fixture, cx);
}

/// A window with nothing in it, for a handler that only needs somewhere to be
/// called from.
struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        div().size_full()
    }
}

/// A listed entry, for a tree built by hand rather than read from a filesystem.
fn entry_at(name: &str, _depth: usize, directory: bool) -> muster_core::files::FileEntry {
    muster_core::files::FileEntry {
        name: name.into(),
        path: name.into(),
        directory,
    }
}

fn inspector_note(checkout: &str, id: &str, outdated: bool) -> muster_core::review::ReviewNote {
    use muster_core::review::{review_anchor_hash, ReviewNote, ReviewSide};
    ReviewNote {
        id: id.into(),
        checkout_id: checkout.into(),
        path: "file.rs".into(),
        side: ReviewSide::New,
        line_start: 1,
        line_end: None,
        content: id.into(),
        code: "value".into(),
        code_hash: review_anchor_hash("value"),
        outdated,
    }
}

#[gpui_kit::test]
async fn inspector_copy_uses_only_the_open_reviews_included_notes(cx: &mut TestAppContext) {
    let fixture = open_git_with(cx, |nav| {
        nav.panel_width = 200.;
        nav.column_sidebar_share = 0.90;
    });
    let checkout = &fixture.checkout;
    std::fs::write(fixture.root.join("file.rs"), "value\n").unwrap();
    let outdated = inspector_note(checkout, "excluded", true);
    fixture.view.update(cx, |app, cx| {
        app.files_panel.inspector_tab = InspectorTab::Changes;
        app.files_panel
            .git_status
            .insert(checkout.clone(), status_of(&[("file.rs", "M")]));
        app.review.notes.insert(
            checkout.clone(),
            vec![
                inspector_note(checkout, "included", false),
                outdated.clone(),
            ],
        );
        app.diff_pane.open_diff = Some(("another-checkout".into(), None));
        cx.notify();
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("changes-copy-review").is_none());
        let open = window.find("changes-open-review").bounds();
        assert!(window.find("changes-review-toggle").bounds().right() <= open.left());
        assert!(open.right() <= window.find("inspector-panel").bounds().right());
        for exporting in [true, false] {
            fixture.view.update(cx, |app, cx| {
                app.diff_pane.open_diff = Some((checkout.clone(), None));
                app.review.exporting = exporting;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("changes-open-review").is_none());
            assert_eq!(
                window.find("changes-copy-review").disabled() == Some(true),
                exporting
            );
        }
        assert_eq!(
            window.find("changes-review-toggle").label(),
            Some("Review notes: 2 saved · 1 included")
        );
        assert!(window
            .find("changes-review-help")
            .label()
            .unwrap()
            .contains("Copying completes only the included notes."));
        window.click("inspector-layout", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let panel = window.find("inspector-panel").bounds();
        assert_eq!(panel.size.height, px(120.));
        let dock = window.find("inspector-layout").bounds();
        window.scroll(
            "all-changes",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-600.))),
            cx,
        );
        window.render_frame(cx);
        let copy = window.find("changes-copy-review");
        assert_eq!(copy.label(), Some("Copy review · 1 note"));
        assert!(copy.visible() && copy.bounds().origin.y >= dock.bottom());
        assert!(copy.bounds().bottom() <= panel.bottom());
        assert_eq!(window.find("inspector-layout").bounds(), dock);
        window.click("changes-copy-review", cx);
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        !fixture.view.read(cx).review.exporting
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let review = &fixture.view.read(cx).review;
        assert_eq!(review.notes[checkout], [outdated]);

        let markdown = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(markdown.contains("> included") && !markdown.contains("> excluded"));
        assert_eq!(window.find("changes-copy-review").disabled(), Some(true));
        fixture.view.update(cx, |app, cx| {
            app.toggle_include_outdated(cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("changes-review-toggle").label(),
            Some("Review notes: 1 saved · 1 included")
        );
        fixture.view.update(cx, |app, cx| {
            app.navigation.repos[0].checkouts[0].repo_id = "unavailable".into();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("changes-copy-review").is_none());
        assert!(window.try_find("changes-open-review").is_none());
    })
    .unwrap();
    close(&fixture, cx);
}

#[gpui_kit::test]
async fn inspector_open_review_respects_a_dirty_document(cx: &mut TestAppContext) {
    let fixture = open_git(cx);
    std::fs::write(fixture.root.join("draft.txt"), "original").unwrap();
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture.view.update(cx, |app, cx| {
            let repo = app.navigation.repos[0].clone();
            let checkout = app.navigation.checkout(&fixture.checkout).unwrap().clone();
            app.files_panel.inspector_tab = InspectorTab::Changes;
            app.review.notes.insert(
                checkout.id.clone(),
                vec![inspector_note(&checkout.id, "pending", false)],
            );
            app.request_document(repo, checkout, "draft.txt".into(), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(fixture.handle, Duration::from_secs(10), |_, cx| {
        fixture.view.read(cx).document_pane.open_document.is_some()
    })
    .await;
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        click_editor(&fixture, window, cx);
        window.input(" draft", cx);
        window.click("changes-open-review", cx);
    })
    .unwrap();
    assert!(!confirmation_open(fixture.handle, cx));
    assert!(draw_until(&fixture, cx, "select-item-draft.txt (edited)"));
    cx.update_window(fixture.handle, |_, window, cx| {
        assert!(fixture.view.read(cx).diff_pane.open_diff.is_some());
        window.click("select-item-draft.txt (edited)", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(fixture.view.read(cx).diff_pane.open_diff.is_none());
        assert_eq!(editor_text(&fixture, cx), "original draft");
        assert_eq!(
            fixture.view.read(cx).review.notes[&fixture.checkout].len(),
            1
        );
    })
    .unwrap();
    close(&fixture, cx);
}
