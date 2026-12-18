//! A finite, reproducible cost check for the terminal's hot paths.
//!
//! Every number this module prints is measured on the machine that ran it, at
//! the sizes named here, with the toolchain pinned. Nothing here asserts a
//! budget: a threshold written on one laptop is a lie on another, and a test
//! that fails on a slow CI box teaches people to ignore it. What it does is
//! make the measurement reproducible — same sizes, same loop counts, same
//! printed table — so two runs can be compared and a regression can be seen as
//! a number rather than as a feeling.
//!
//! ## Running it
//!
//! ```sh
//! scripts/perf-native.sh
//! ```
//!
//! or directly:
//!
//! ```sh
//! rustup run 1.100.1 cargo test --locked -p muster perf:: \\
//!   --release -- --ignored --nocapture --test-threads=1
//! ```
//!
//! ## What it does not measure
//!
//! It does not paint. Headless shaping has no GPU, no font rasteriser and no
//! compositor, so a frame here is a snapshot and nothing else. Real rendering,
//! real input and real GPU latency are not in these numbers and must not be
//! read into them.

use crate::inspector::{prepare_tree, status_index, StatusIndex, TreeSource};
use gpui_kit::test::TestWindowExt;
use gpui_kit::AppContext;
use gpui_kit::{div, Context, IntoElement, Render, TestAppContext, Window};
use muster_core::files::FileEntry;
use muster_core::navigation::{ChangedFile, DiffHunk, DiffOrigin, FileDiff, GitStatus};
use muster_core::window::WindowGeometry;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How a grid is named in the report, so every case reads the same way.
fn grid(size: (u16, u16)) -> String {
    format!("{}x{}", size.0, size.1)
}

/// The loop counts, so two runs do the same work.
const ITERATIONS: usize = 2_000;

/// A common terminal grid and a large grid, identical across runs.
const SIZES: [(u16, u16); 2] = [(80, 24), (300, 100)];

/// One checkout's tree, as `(folders, files per folder)`, identical across runs.
///
/// Every folder is open, because a tree that has been walked is the tree this
/// measurement is about: preparation walks every visible row, not the sixty-odd
/// rows that happen to be on screen.
const TREES: [(usize, usize); 2] = [(10, 10), (40, 24)];

/// How many of the tree's rows Git had something to say about, as a share of them.
const CHANGED_SHARE: usize = 3;

/// One measured figure.
struct Figure {
    name: &'static str,
    total: Duration,
    each: Duration,
}

/// Time `work` `ITERATIONS` times and report it.
fn measure(name: &'static str, mut work: impl FnMut()) -> Figure {
    let start = Instant::now();
    for _ in 0..ITERATIONS {
        work();
    }
    let total = start.elapsed();
    Figure {
        name,
        total,
        each: total / ITERATIONS as u32,
    }
}

fn report(label: &str, figures: &[Figure]) {
    println!("\n== {label} ==");
    println!("{:<34} {:>12} {:>12}", "operation", "total", "each");
    for figure in figures {
        println!(
            "{:<34} {:>12} {:>12}",
            figure.name,
            format!("{:.3} ms", figure.total.as_secs_f64() * 1e3),
            format!("{:.3} us", figure.each.as_secs_f64() * 1e6)
        );
    }
}

/// The hot paths, at one size, against a live child.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_snapshot_title_and_selection() {
    // Each case owns its own backend, so a closed session leaves nothing behind.
    for size in SIZES {
        // A child that fills the grid and then waits: the measurement is of a
        // grid with something in it, not of an empty one.
        let session = script_session(&format!(
            "i=0; while [ $i -lt {} ]; do printf 'line %s padded padding padding padding\\n' \"$i\"; i=$((i+1)); done; printf '\\033]2;perf-ready\\007'; sleep 30",
            size.1 * size.0 / 2
        ), size);
        wait_for_output(&session);
        session.select((0, 0), (usize::from(size.1) - 2, usize::from(size.0) - 1));
        assert!(!session
            .selection_text()
            .expect("a populated selection")
            .is_empty());

        let title = measure("session.title()", || {
            std::hint::black_box(session.title());
        });
        let selection = measure("session.selection_text()", || {
            std::hint::black_box(session.selection_text());
        });
        let range = measure("session.selection_range()", || {
            std::hint::black_box(session.selection_range());
        });
        let snapshot = measure("session.snapshot()", || {
            std::hint::black_box(session.snapshot());
        });
        let painted = measure("session.painting_snapshot()", || {
            std::hint::black_box(session.painting_snapshot());
        });
        report(&grid(size), &[title, selection, range, snapshot, painted]);
        assert!(session.close().wait().expect("close completes").closed);
    }
}

/// What an idle session costs, which is what a hidden window wakes up for.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_idle_session() {
    // Each case owns its own backend, so a closed session leaves nothing behind.
    let session = script_session("printf '\\033]2;perf-ready\\007'; sleep 30", (300, 100));
    wait_for_output(&session);
    // Nothing has been drawn, so nothing changes between iterations: this is
    // the floor, not a working session.
    let idle = measure("idle session.title()", || {
        std::hint::black_box(session.title());
    });
    let idle_snapshot = measure("idle session.snapshot()", || {
        std::hint::black_box(session.snapshot());
    });
    let start = Instant::now();
    assert!(session.close().wait().expect("close completes").closed);
    let elapsed = start.elapsed();
    report(
        &grid((300, 100)),
        &[
            idle,
            idle_snapshot,
            Figure {
                name: "close().wait()",
                total: elapsed,
                each: elapsed,
            },
        ],
    );
}

/// A window with nothing in it, which is all this case needs: preparation
/// measures text and builds no element.
struct Empty;

impl Render for Empty {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// What a checkout's tree looks like to the window, held in memory.
///
/// The listings, the folders that are open, the ones still answering and the
/// ones that failed, and the Git status a share of the rows carry. It is built
/// once per case and never changes, so every measured iteration prepares exactly
/// the same tree, which is what makes two runs comparable.
struct TreeFixture {
    checkout: String,
    entries: HashMap<(String, String), Vec<FileEntry>>,
    loading: HashSet<(String, String)>,
    errors: HashMap<(String, String), String>,
    expanded: HashSet<(String, String)>,
    /// The checkout's changed files as the window holds them: the status itself and
    /// the index the tree reads out of it, both built when the read was accepted.
    status: GitStatus,
    statuses: StatusIndex,
    rows: usize,
}

/// A tree of `folders` open folders holding `per_folder` files each.
fn tree_fixture(folders: usize, per_folder: usize) -> TreeFixture {
    let checkout = "perf-checkout".to_owned();
    let mut entries = HashMap::new();
    let mut loading = HashSet::new();
    let mut errors = HashMap::new();
    let mut expanded = HashSet::new();
    let mut rows = folders;
    let root: Vec<FileEntry> = (0..folders)
        .map(|folder| FileEntry {
            name: format!("folder-{folder:03}"),
            path: format!("folder-{folder:03}"),
            directory: true,
        })
        .collect();
    entries.insert((checkout.clone(), String::new()), root);
    for folder in 0..folders {
        let directory = format!("folder-{folder:03}");
        let children: Vec<FileEntry> = (0..per_folder)
            .map(|file| FileEntry {
                name: format!("module_{file:03}.rs"),
                path: format!("{directory}/module_{file:03}.rs"),
                directory: false,
            })
            .collect();
        entries.insert((checkout.clone(), directory.clone()), children);
        expanded.insert((checkout.clone(), directory.clone()));
        // A folder still answering and one that failed, so the notes that stand in
        // for children are part of what is measured rather than an accident of a
        // fixture that never fails to read anything. Either one contributes a note
        // where its children would be, rather than the children themselves.
        let answered = match folder % (folders / 2).max(1) {
            0 => {
                rows += 1;
                loading.insert((checkout.clone(), directory));
                false
            }
            1 => {
                rows += 1;
                errors.insert(
                    (checkout.clone(), directory),
                    "Permission denied (os error 13)".to_owned(),
                );
                false
            }
            _ => true,
        };
        if answered {
            rows += per_folder;
        }
    }
    // A third of the rows carry a status, which is a working checkout rather than
    // one with a whole tree changed.
    let mut files = Vec::new();
    for folder in 0..folders {
        for file in (0..per_folder).step_by(CHANGED_SHARE) {
            files.push(ChangedFile {
                path: format!("folder-{folder:03}/module_{file:03}.rs"),
                old_path: None,
                status: "M".to_owned(),
                additions: Some(file as u64),
                deletions: Some(1),
            });
        }
    }
    let status = GitStatus {
        branch: Some("main".to_owned()),
        head: Some("0f1e2d3".to_owned()),
        default_branch: "main".to_owned(),
        requested_origin: DiffOrigin::DefaultBranch,
        origin: DiffOrigin::DefaultBranch,
        ahead_count: Some(0),
        files,
    };
    let statuses = status_index(&status);
    TreeFixture {
        checkout,
        entries,
        loading,
        errors,
        expanded,
        status,
        statuses,
        rows,
    }
}

/// The file tree's per-render preparation, on a tree held in memory.
///
/// Preparation is what a parent render does before it builds a single element: it
/// walks every visible row of the checkout's tree, reads what Git did to each one
/// and measures how wide the widest of them wants to be. Building the rows on
/// screen, laying them out and painting them are not in these numbers, and neither
/// is the fixture, which is timed and printed on its own so the two are never
/// added together into a figure that describes neither.
///
/// The widths are warm, because a name's width does not change between frames
/// and the window measures each one once. A first frame pays for shaping every
/// name once; the frames after it are what this measures.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_files_tree_preparation(cx: &mut TestAppContext) {
    for (folders, per_folder) in TREES {
        let started = Instant::now();
        let fixture = tree_fixture(folders, per_folder);
        let built = started.elapsed();
        let task = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::app::load_fonts(cx);
            crate::theme::install(cx);
            gpui_kit::open_window(
                crate::app::window_bounds(WindowGeometry::default(), cx),
                cx,
                |_, cx| cx.new(|_| Empty),
            )
        });
        let (handle, _view) = crate::test_window::finish(cx, task).unwrap();
        cx.update_window(handle, |_, window, _| {
            let mut widths = HashMap::new();
            let source = TreeSource {
                checkout: &fixture.checkout,
                entries: &fixture.entries,
                loading: &fixture.loading,
                errors: &fixture.errors,
                expanded: &fixture.expanded,
                statuses: Some(&fixture.statuses),
            };
            // The first preparation measures every name in the tree, which is a
            // cost of the first frame and not of the frames after it.
            let prepared = prepare_tree(&source, &mut widths, window);
            assert_eq!(
                prepared.rows.len(),
                fixture.rows,
                "the fixture is the tree the measurement claims to walk"
            );
            assert_eq!(
                prepared.statuses.map(|index| index.len()),
                Some(fixture.status.files.len()),
                "the index the tree reads is the accepted status, by path"
            );
            let mut widest = 0.;
            let prepared = measure("tree preparation (warm widths)", || {
                widest = prepare_tree(&source, &mut widths, window).widest;
            });
            assert!(widest > 0., "the tree is measured, not skipped");
            report(
                &format!(
                    "tree: {folders} folders x {per_folder} files = {} rows",
                    fixture.rows
                ),
                &[
                    Figure {
                        name: "fixture construction",
                        total: built,
                        each: built,
                    },
                    prepared,
                ],
            );
        })
        .unwrap();
    }
}

/// A window over a synthetic checkout, with one live child to satisfy the app shell.
struct PerfWindow {
    handle: gpui_kit::AnyWindowHandle,
    view: gpui_kit::Entity<crate::app::TerminalWindow>,
    session: crate::terminal::TerminalSession,
}

fn open_perf_window(
    cx: &mut TestAppContext,
    opened: muster_core::navigation::OpenedDirectory,
) -> PerfWindow {
    use std::path::PathBuf;

    let backend: std::sync::Arc<crate::pty::TerminalBackend> =
        crate::pty::TerminalBackend::default().into();
    let mut config = crate::terminal::TerminalSessionConfig::new(
        "muster-perf-app".to_owned(),
        std::env::temp_dir(),
        80,
        24,
        Some(PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-c".to_owned(), "sleep 30".to_owned()]);
    config.status_interval = Duration::from_millis(50);
    config.drain_deadline = Duration::from_millis(200);
    let session = crate::terminal::TerminalSession::spawn(backend.clone(), config)
        .expect("the session spawns");
    let close_session = session.clone();

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::app::load_fonts(cx);
        crate::theme::install(cx);
        cx.set_reduce_motion(true);
    });
    let task = cx.update(|cx| {
        gpui_kit::open_window(
            crate::app::window_bounds(WindowGeometry::default(), cx),
            cx,
            move |window, cx| {
                cx.new(move |cx| {
                    let mut app =
                        crate::app::TerminalWindow::with_session(session, backend, window, cx);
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

    PerfWindow {
        handle,
        view,
        session: close_session,
    }
}

fn close_perf_window(fixture: PerfWindow, cx: &mut TestAppContext) {
    let PerfWindow {
        handle,
        view,
        session,
    } = fixture;
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    drop(view);
    session.close().wait().expect("close completes");
    cx.run_until_parked();
}

fn large_diff_fixture(file_count: usize, rows_per_file: usize) -> (GitStatus, Vec<FileDiff>) {
    let mut changed_files = Vec::with_capacity(file_count);
    let mut diffs = Vec::with_capacity(file_count);
    for file in 0..file_count {
        let path = format!("src/module_{file:03}.rs");
        let mut original = String::new();
        let mut modified = String::new();
        let mut removed = String::new();
        let mut added = String::new();
        for row in 0..rows_per_file {
            let old_line = format!("pub fn item_{file}_{row}() -> usize {{ {row} }}\n");
            let new_line = format!("pub fn item_{file}_{row}() -> usize {{ {} }}\n", row + 1);
            original.push_str(&old_line);
            modified.push_str(&new_line);
            removed.push('-');
            removed.push_str(&old_line);
            added.push('+');
            added.push_str(&new_line);
        }
        let patch = format!(
            "diff --git a/{path} b/{path}\nindex 0000000..1111111 100644\n--- a/{path}\n+++ b/{path}\n@@ -1,{rows_per_file} +1,{rows_per_file} @@\n{removed}{added}"
        );
        let total_lines = patch.lines().count();
        changed_files.push(ChangedFile {
            path: path.clone(),
            old_path: None,
            status: "M".to_owned(),
            additions: Some(rows_per_file as u64),
            deletions: Some(rows_per_file as u64),
        });
        diffs.push(FileDiff {
            path,
            patch,
            syntax_sources: Some([
                std::sync::Arc::<str>::from(original),
                std::sync::Arc::<str>::from(modified),
            ]),
            revision: format!("perf-{file}"),
            hunks: vec![DiffHunk {
                start_line: 1,
                end_line: rows_per_file as u64,
            }],
            total_lines,
            is_binary: false,
            image: None,
            large: true,
            too_large: false,
            symlink_target: None,
        });
    }
    (
        GitStatus {
            branch: Some("main".to_owned()),
            head: Some("0f1e2d3".to_owned()),
            default_branch: "main".to_owned(),
            requested_origin: DiffOrigin::DefaultBranch,
            origin: DiffOrigin::DefaultBranch,
            ahead_count: Some(0),
            files: changed_files,
        },
        diffs,
    )
}

/// Measure query churn through the mounted command, including deferred updates
/// and headless layout. Synthetic rows share one shell; no row is activated.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_session_picker_filter_churn(cx: &mut TestAppContext) {
    use crate::command_palette::PaletteAction;
    use muster_core::workspace::{Session, SessionStatus, SessionType};

    const ROUNDS: u32 = 32;
    for count in [64, 1024] {
        let directory = tempfile::tempdir().unwrap();
        let mut opened = muster_core::navigation::open_directory(directory.path()).unwrap();
        opened.repo.name = "Atlas".into();
        let checkout = opened.checkout_id.clone();
        let fixture = open_perf_window(cx, opened);
        cx.update_window(fixture.handle, |_, window, cx| {
            fixture.view.update(cx, |app, cx| {
                let terminals = &mut app.terminals_state.terminals;
                let source = &terminals[fixture.session.id()];
                let (view, shell) = (source.view.clone(), source.shell.clone());
                for index in 0..count {
                    let id = format!("worker-{index}");
                    terminals.insert(
                        id.clone(),
                        crate::app::LiveTerminal {
                            checkout_id: checkout.clone(),
                            view: view.clone(),
                            shell: shell.clone(),
                        },
                    );
                    assert!(app.navigation.add_session(
                        Session {
                            id,
                            checkout_id: checkout.clone(),
                            name: "Worker".into(),
                            created_at: "fixture".into(),
                            session_type: SessionType::Shell,
                            status: SessionStatus::Active,
                        },
                        None
                    ));
                }
                assert!(PaletteAction::SwitchSession.run_shortcut(app, window, cx));
            });
        })
        .unwrap();
        let draw = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        };
        draw(cx);
        cx.update_window(fixture.handle, |_, window, cx| window.input("atlas", cx))
            .unwrap();
        draw(cx);
        let mut total = Duration::ZERO;
        for round in 0..=ROUNDS {
            let start = Instant::now();
            for narrow in [true, false] {
                cx.update_window(fixture.handle, |_, window, cx| {
                    if narrow {
                        window.input("x", cx);
                    } else {
                        window.press("backspace", cx);
                    }
                })
                .unwrap();
                draw(cx);
                if round == 0 {
                    cx.update_window(fixture.handle, |_, window, _| {
                        assert_eq!(
                            window.try_find("session-choice-worker-0").is_some(),
                            !narrow
                        );
                    })
                    .unwrap();
                }
            }
            if round != 0 {
                total += start.elapsed();
            }
        }
        report(
            &format!("session picker: {count} synthetic rows"),
            &[Figure {
                name: "all → none → all + layout",
                total,
                each: total / ROUNDS,
            }],
        );
        close_perf_window(fixture, cx);
    }
}

/// The app's central diff state preparing and drawing many files and rows.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_large_diff_through_app_state(cx: &mut TestAppContext) {
    // Keep the original multi-file workload. Use a single file for the size
    // series so only the row count changes. Each source row yields a +/- pair.
    for (files, rows_per_file) in [(48, 40), (1, 50), (1, 500), (1, 2_500)] {
        measure_diff_case(cx, files, rows_per_file);
    }
}

fn measure_diff_case(cx: &mut TestAppContext, files: usize, rows_per_file: usize) {
    let directory = tempfile::tempdir().expect("the checkout directory is created");
    let opened = muster_core::navigation::open_directory(directory.path())
        .expect("the checkout is discovered");
    let checkout = opened.checkout_id.clone();
    let started = Instant::now();
    let (status, diffs) = large_diff_fixture(files, rows_per_file);
    let construction = started.elapsed();
    let first_path = diffs[0].path.clone();
    let fixture = open_perf_window(cx, opened);
    fixture.view.update(cx, |app, cx| {
        app.files_panel.git_status.insert(checkout.clone(), status);
        for diff in diffs {
            app.diff_pane
                .expanded_diffs
                .insert((checkout.clone(), diff.path.clone()));
            app.files_panel
                .git_diff
                .insert((checkout.clone(), diff.path.clone()), diff);
        }
        app.open_changes(&checkout, None, cx);
    });

    // Each revision enqueues highlighting on the test executor. Without
    // yielding, 2,000 canceled generations retain their patch data until
    // teardown. Drain between samples, outside the timed synchronous work.
    let mut total = Duration::ZERO;
    let mut generation = 0u64;
    for _ in 0..ITERATIONS {
        let started = Instant::now();
        generation = generation.wrapping_add(1);
        fixture.view.update(cx, |app, cx| {
            if let Some(diff) = app
                .files_panel
                .git_diff
                .get_mut(&(checkout.clone(), first_path.clone()))
            {
                diff.revision = format!("perf-{generation}");
            }
            cx.notify();
        });
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        total += started.elapsed();
        if generation.is_multiple_of(25) {
            cx.run_until_parked();
        }
    }
    let diff = Figure {
        name: "diff prepare + render",
        total,
        each: total / ITERATIONS as u32,
    };
    report(
        &format!(
            "diff: files={files}, {} data rows",
            files * rows_per_file * 2
        ),
        &[
            Figure {
                name: "fixture construction",
                total: construction,
                each: construction,
            },
            diff,
        ],
    );
    close_perf_window(fixture, cx);
}

/// Open a large Rust document in the app's editor and draw its syntax highlighting.
#[gpui_kit::test]
#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]
fn perf_open_and_highlight_large_document(cx: &mut TestAppContext) {
    const LINES: usize = 3_000;
    const PATH: &str = "src/large.rs";

    let directory = tempfile::tempdir().expect("the checkout directory is created");
    std::fs::create_dir_all(directory.path().join("src")).expect("the source directory is created");
    let started = Instant::now();
    let mut source = String::new();
    for line in 0..LINES {
        source.push_str(&format!(
            "pub fn item_{line:04}() -> usize {{ {} }} // syntax baseline\n",
            line % 101
        ));
    }
    std::fs::write(directory.path().join(PATH), &source).expect("the document is written");
    let opened = muster_core::navigation::open_directory(directory.path())
        .expect("the checkout is discovered");
    let checkout = opened
        .repo
        .checkouts
        .iter()
        .find(|item| item.id == opened.checkout_id)
        .expect("the selected checkout is present")
        .clone();
    let preview = muster_core::files::read_preview(&opened.repo, &checkout, PATH)
        .expect("the document is read");
    let construction = started.elapsed();
    let checkout_id = opened.checkout_id.clone();
    let fixture = open_perf_window(cx, opened);

    let document = measure("open + highlight + render", || {
        fixture.view.update(cx, |app, _| {
            app.document_pane.document_request = app.document_pane.document_request.wrapping_add(1);
            app.document_pane.document_view = None;
            app.document_pane.document_target = None;
            app.document_pane.open_document = Some((
                checkout_id.clone(),
                crate::document::DocumentPreview::Text(preview.clone()),
            ));
        });
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    });
    // Reopening includes editor construction, copying the source and the
    // first parse. A chrome repaint should reuse that view and its syntax.
    let repaint = measure("retained editor + render", || {
        fixture.view.update(cx, |_, cx| cx.notify());
        cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    });
    report(
        &format!("document: Rust, {LINES} lines"),
        &[
            Figure {
                name: "fixture construction",
                total: construction,
                each: construction,
            },
            document,
            repaint,
        ],
    );
    close_perf_window(fixture, cx);
}

/// A child running `script` under `/bin/sh`, with a short drain deadline so a
/// measurement is not dominated by waiting for a child to be polite.
fn script_session(script: &str, size: (u16, u16)) -> crate::terminal::TerminalSession {
    use std::path::PathBuf;
    use std::time::Duration;
    let mut config = crate::terminal::TerminalSessionConfig::new(
        format!("muster-perf-{}", script.len()),
        std::env::temp_dir(),
        size.0,
        size.1,
        Some(PathBuf::from("/bin/sh")),
    );
    config.args = Some(vec!["-c".to_owned(), script.to_owned()]);
    config.status_interval = Duration::from_millis(50);
    config.drain_deadline = Duration::from_millis(200);
    let session =
        crate::terminal::TerminalSession::spawn(backend(), config).expect("the session spawns");
    session
        .start_at(size.0, size.1)
        .expect("the session takes its size");
    session
}

fn backend() -> std::sync::Arc<crate::pty::TerminalBackend> {
    crate::pty::TerminalBackend::default().into()
}

/// The final OSC title is a barrier: preceding output has all been parsed.
fn wait_for_output(session: &crate::terminal::TerminalSession) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if session.title().as_deref() == Some("perf-ready") {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("child output did not finish within ten seconds");
}
