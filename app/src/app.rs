//! Native workspace window. Terminal entities are retained by session identity;
//! navigation and folding never own (or restart) a PTY.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, Weak,
};
use std::time::Duration;

#[cfg(test)]
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariant},
    input::{InputEvent, InputState},
    resizable::{h_resizable, resizable_panel, v_resizable, ResizableState},
    Disableable, TitleBar, WindowExt,
};
use gpui_kit::{
    canvas, div, prelude::FluentBuilder, px, size, AnyElement, App, AppContext, Bounds, Context,
    Entity, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, PathPromptOptions, Pixels, Point, Render, ScrollHandle, SharedString, Size,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, TitlebarOptions,
    WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions,
};
use muster_core::navigation::{self, DiffTotals, GitReadBudget, PanelLayout};
use muster_core::profile::Profile;
use muster_core::settings::FollowWorktree;
use muster_core::window::WindowGeometry;
use muster_core::workspace::{
    Checkout, Repo, RepoKind, Session, SessionStatus as SavedSessionStatus, SessionType,
};

use crate::document::DocumentPreview;
use crate::navigation::{foreground_program, session_title, ForegroundProgram, Navigation};
use crate::open_directory::OpenDirectoryDraft;
use crate::pty::TerminalBackend;
// The test suites drive these two through the window, so the parent module
// names them rather than each suite reaching into the module that owns them.
#[cfg(test)]
use crate::titlebar::{crumb_glyph, CrumbGlyph};
#[cfg(test)]
use crate::worktree_dialog::close_worktree_dialog;

use crate::session_owner::{OwnedShell, SessionOwner, UNMEASURED_CELL};
use crate::sidebar::{
    sidebar_scroll_step, SidebarDrag, SidebarDragKind, SidebarDropRegion, SidebarDropTarget,
    SidebarRowBounds, SIDEBAR_DRAG_THRESHOLD, SIDEBAR_SCROLL_EDGE,
};
use crate::state_writer::StateWriter;
use crate::terminal::{ShellState, TerminalSession, TerminalSessionConfig, TerminalView};
use crate::theme::{compact::HEADER_HEIGHT, Roles};
use crate::titlebar::Crumb;
use crate::tooltip::Tooltips;
use crate::worktree_dialog::{WorktreeDraft, WorktreeRemovalDraft};

static NEXT_SESSION: AtomicU64 = AtomicU64::new(0);

/// The platform UI face used for app chrome and the text measured to fit it.
pub(crate) const UI_FONT_FAMILY: &str = ".SystemUIFont";
pub(crate) const MONO_FONT_FAMILY: &str = "Fira Code";

/// Register the bundled faces on the application's text system.
///
/// Called before the first window opens, because a family that is missing when
/// the first frame is laid out is one GPUI quietly answers with a fallback.
/// The regular face and the bold face both go in: the rows set a weight. The
/// icon face goes in with them, because the terminal draws its private use
/// glyphs with it from the first frame.
pub fn load_fonts(cx: &App) {
    if let Err(error) = cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/FiraCode-Regular.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/FiraCode-Bold.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/NerdSymbols.ttf").as_slice()),
    ]) {
        log::error!("muster: bundled sidebar fonts could not load: {error}");
    }
}

pub(crate) fn sidebar_text_width(window: &Window, text: &str, size: f32) -> gpui_kit::Pixels {
    let style = gpui_kit::TextStyle {
        font_family: UI_FONT_FAMILY.into(),
        font_size: px(size).into(),
        ..Default::default()
    };
    let run = style.to_run(text.len());
    window
        .text_system()
        .shape_line(text.into(), px(size), &[run], None)
        .width()
}

/// How far the baseline of a line of text sits above the foot of its box.
///
/// A text's box is a line box, and the baseline sits inside it: the larger the
/// text, the further its baseline is from the foot. Two texts of different
/// sizes whose boxes are aligned at the foot therefore do not share a
/// baseline — the smaller one hangs below the larger one by the difference of
/// these two numbers.
pub(crate) fn baseline_from_bottom(
    window: &Window,
    size: f32,
    weight: gpui_kit::FontWeight,
) -> f32 {
    let style = gpui_kit::TextStyle {
        font_family: UI_FONT_FAMILY.into(),
        font_size: px(size).into(),
        font_weight: weight,
        ..Default::default()
    };
    let line_height = style
        .line_height
        .to_pixels(style.font_size, window.rem_size());
    let font_id = window.text_system().resolve_font(&gpui_kit::Font {
        family: UI_FONT_FAMILY.into(),
        features: Default::default(),
        fallbacks: None,
        weight,
        style: gpui_kit::FontStyle::Normal,
    });
    let ascent = window.text_system().ascent(font_id, px(size));
    let descent = window.text_system().descent(font_id, px(size));
    ((line_height - ascent + descent) / 2.).as_f32()
}

/// A width per text at one size, by the size it was measured at.
///
/// Two maps rather than one keyed by `(text, size)`: the tree asks for the same
/// name on every frame it draws, and a key spelled out of the name to look that
/// name up is an allocation per row per frame — which is most of what a remembered
/// width would cost.
pub(crate) type WidthCache = HashMap<u32, HashMap<String, f32>>;
const MAX_WIDTH_CACHE_SIZES: usize = 4;
const MAX_WIDTH_CACHE_ENTRIES_PER_SIZE: usize = 8192;

fn should_cache_width(widths: &WidthCache, size: u32, text: &str) -> bool {
    (widths.contains_key(&size) || widths.len() < MAX_WIDTH_CACHE_SIZES)
        && widths.get(&size).is_none_or(|texts| {
            texts.contains_key(text) || texts.len() < MAX_WIDTH_CACHE_ENTRIES_PER_SIZE
        })
}

/// The width a piece of text is at a size, remembered.
///
/// A panel that scrolls sideways has to know how wide its rows want to be, and it
/// asks every frame it draws. A name does not change between frames, so it is
/// measured once and read ever after: the key is the text and the size, because
/// those are what the width is a function of.
pub(crate) fn measured_width(
    widths: &mut WidthCache,
    window: &Window,
    text: &str,
    size: f32,
) -> f32 {
    let at_size = size.to_bits();
    if let Some(width) = widths.get(&at_size).and_then(|texts| texts.get(text)) {
        return *width;
    }
    let width = sidebar_text_width(window, text, size).as_f32();
    if should_cache_width(widths, at_size, text) {
        widths
            .entry(at_size)
            .or_default()
            .insert(text.to_owned(), width);
    }
    width
}

/// Keep the identifying tail of a namespaced branch or session title.
pub(crate) fn fitted_name(window: &Window, name: &str, room: f32, size: f32) -> String {
    if sidebar_text_width(window, name, size).as_f32() <= room {
        return name.to_owned();
    }
    let segments = name
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let mut candidate = name.to_owned();
    for start in 1..segments.len() {
        candidate = format!("…/{}", segments[start..].join("/"));
        if sidebar_text_width(window, &candidate, size).as_f32() <= room {
            break;
        }
    }
    candidate
}

pub(crate) fn sidebar_name(window: &Window, name: &str, room: f32) -> String {
    fitted_name(window, name, room, 13.)
}

/// A non-tab-stop focus scope lets sibling controls reveal a row's trailing slot.
pub(crate) fn sidebar_row_focus(
    window: &mut Window,
    cx: &mut App,
    id: &str,
) -> (gpui_kit::FocusHandle, bool) {
    let state = window.use_keyed_state(
        SharedString::from(format!("row-focus-{id}")),
        cx,
        |window, cx| {
            let handle = cx.focus_handle().tab_index(-1);
            let enter = cx.weak_entity();
            let leave = enter.clone();
            let entered = window.on_focus_in(&handle, cx, move |_, cx| {
                let _ = enter.update(cx, |_, cx| cx.notify());
            });
            let left = window.on_focus_out(&handle, cx, move |_, _, cx| {
                let _ = leave.update(cx, |_, cx| cx.notify());
            });
            (handle, entered, left)
        },
    );
    let handle = state.read(cx).0.clone();
    let focused = handle.contains_focused(window, cx);
    (handle, focused)
}

/// The ink a quiet control wears at rest.
///
/// Set on the control rather than in its variant so the variant's hover ink
/// can win: GPUI refines a hover style after the rest style, which is what
/// makes a control lift to full ink on hover happen here at all.
pub(crate) fn sidebar_faint_ink(cx: &App) -> gpui_kit::Hsla {
    Roles::of(cx).text_muted
}

pub(crate) fn sidebar_repo_path(
    window: &Window,
    root: &str,
    name: &str,
    width: f32,
    has_menu: bool,
) -> String {
    let fixed = 2. * crate::theme::compact::INSET
        + crate::sidebar::REPO_PREFIX
        + sidebar_text_width(window, name, crate::sidebar::HEADING_NAME_SIZE).as_f32()
        + 8.
        + if has_menu { 28. } else { 0. };
    let available = px((width - fixed).max(0.));
    if available <= px(0.) {
        return String::new();
    }
    if sidebar_text_width(window, root, 11.) <= available {
        return root.to_owned();
    }

    // Start at the leaf, not at the drive. A deep checkout used to rebuild
    // and shape every long prefix that couldn't possibly fit on each frame.
    let mut best = String::new();
    for (start, _) in root.rmatch_indices(['/', '\\']) {
        if start == 0 || start + 1 == root.len() {
            continue;
        }
        let candidate = format!("…{}", &root[start..]);
        if sidebar_text_width(window, &candidate, 11.) > available {
            break;
        }
        best = candidate;
    }
    best
}

/// Visible hints and the keyboard reference use the same platform spelling.
#[cfg(target_os = "macos")]
pub(crate) const COMMANDS_HINT: &str = "⌘⇧P";
#[cfg(not(target_os = "macos"))]
pub(crate) const COMMANDS_HINT: &str = "Ctrl+Shift+P";
#[cfg(target_os = "macos")]
pub(crate) const OPEN_DIRECTORY_HINT: &str = "⌘⇧O";
#[cfg(not(target_os = "macos"))]
pub(crate) const OPEN_DIRECTORY_HINT: &str = "Ctrl+Shift+O";
#[cfg(target_os = "macos")]
pub(crate) const ALL_CHANGES_HINT: &str = "⌘⇧G";
#[cfg(not(target_os = "macos"))]
pub(crate) const ALL_CHANGES_HINT: &str = "Ctrl+Shift+G";

static OWNERS: Mutex<Vec<Weak<SessionOwner>>> = Mutex::new(Vec::new());
const INITIAL_COLUMNS: u16 = 80;
const INITIAL_ROWS: u16 = 24;
/// How often the window wakes up to consider what is due.
const TICK: Duration = Duration::from_secs(2);

/// How many maintenance ticks pass between two line-count passes, on screen.
///
/// Every tick re-reads Git's worktree list; a line count is a full read of
/// every changed file on top of that, so it runs once every ten seconds rather
/// than once every two.
const COUNT_EVERY_TICKS: u64 = 5;

/// A full pass every minute keeps inactive rows current even while the window
/// is hidden. File contents can change without changing Git's file count.
const FULL_COUNT_EVERY_TICKS: u64 = 30;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CountScope {
    Focused,
    All,
}

/// The same interval for discovery, off screen.
const HIDDEN_DISCOVER_EVERY_TICKS: u64 = 30;

/// How long one background pass over the repositories may take.
///
/// One deadline for the pass rather than for each Git subprocess: a window
/// with twenty repositories spends twenty seconds, not twenty minutes, and a
/// pass that runs out reports that instead of numbers it did not finish
/// counting.
const SWEEP_BUDGET: Duration = Duration::from_secs(20);

/// How long one checkout's Git reads may take inside that pass.
///
/// The smaller of this and what is left of the sweep. A repository on a
/// network mount or a spinning disk can spend its whole slice and be cut off,
/// while every other checkout is still counted from what remains.
const CHECKOUT_BUDGET: Duration = Duration::from_secs(5);

/// How long one repository's discovery may take inside a pass.
///
/// The same shape as `CHECKOUT_BUDGET`, and for the same reason: the pass
/// shares one deadline, and without a slice of its own the first repository to
/// be slow would spend it on itself and starve every repository listed after it.
const REPO_BUDGET: Duration = Duration::from_secs(5);

/// How many checkouts one pass counts at the same time.
///
/// Enough to overlap the Git reads without asking Git for the whole worktree
/// list N times over: the pass is bounded by the slowest batch, and the batch
/// is bounded by the slowest checkout in it.
const SWEEP_CONCURRENCY: usize = 4;

/// How often the background reads run, in maintenance ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cadence {
    /// Ticks between repository discovery passes.
    pub(crate) discover_every: u64,
    /// Ticks between line-count passes.
    pub(crate) count_every: u64,
}

/// The cadence for a window in this state.
///
/// Hidden slows the reads down and stops the repaints; it does not stop them,
/// because the counts are a fact about the working tree rather than about the
/// window, and a number that only moves while somebody is looking at it is a
/// number that is wrong the moment they look away.
pub(crate) const fn cadence(visible: bool) -> Cadence {
    if visible {
        Cadence {
            discover_every: 1,
            count_every: COUNT_EVERY_TICKS,
        }
    } else {
        Cadence {
            discover_every: HIDDEN_DISCOVER_EVERY_TICKS,
            count_every: FULL_COUNT_EVERY_TICKS,
        }
    }
}

/// One checkout waiting to be counted, with the repository it belongs to.
type CountWork = (String, Arc<Repo>, Checkout);

/// Count every checkout, at most [`SWEEP_CONCURRENCY`] reads at a time.
///
/// Bounded in three ways that answer three different worries. One
/// [`GitReadBudget`] bounds the whole pass, so the wall-clock cost of the
/// workspace is capped whatever it contains. A per-checkout slice bounds one
/// slow repository, so it cannot spend the pass's time on itself. And the
/// batch size bounds how many Git subprocesses exist at once, so a workspace
/// with a hundred worktrees does not fork a hundred `git diff` processes.
///
/// Every checkout gets an answer, including the ones a deadline cut short: a
/// timeout is a reason to report "not counted", and reporting it is what keeps
/// an unfinished read from looking like an empty working tree.
async fn count_sweep(
    work: Vec<CountWork>,
    origin: navigation::DiffOrigin,
    executor: gpui_kit::BackgroundExecutor,
) -> Vec<(String, String, Result<DiffTotals, String>)> {
    let sweep = GitReadBudget::new(SWEEP_BUDGET);
    let mut counted = Vec::with_capacity(work.len());
    let mut remaining = work.into_iter();
    loop {
        let batch = remaining
            .by_ref()
            .take(SWEEP_CONCURRENCY)
            .collect::<Vec<_>>();
        if batch.is_empty() {
            break;
        }
        let mut reads = Vec::with_capacity(batch.len());
        for item in batch {
            // The slice is taken before the read starts, so a checkout that
            // finds the sweep nearly over is told so rather than begun.
            let within =
                GitReadBudget::new(sweep.remaining().unwrap_or_default().min(CHECKOUT_BUDGET));
            // Every read is asked for the same origin, so each one carries its
            // own copy of it.
            let origin = origin.clone();
            reads.push(executor.spawn(async move {
                let total = navigation::diff_totals_for_checkout(&item.1, &item.2, origin, within);
                (item.0, item.2.path, total)
            }));
        }
        for read in reads {
            counted.push(read.await);
        }
    }
    counted
}
#[cfg(test)]
pub(crate) use crate::session_owner::{end_shell, host, spawn_and_claim};
#[cfg(test)]
use crate::terminal::CellMetrics;

// Kit Button already has a stable ID, but only exposes the generic interactive
// trait. Use GPUI's native stateful setters on that same interactivity, so a
// selection state describes the real focused control, not a second node.
pub(crate) struct StatefulButton(Button);
impl InteractiveElement for StatefulButton {
    fn interactivity(&mut self) -> &mut gpui_kit::Interactivity {
        self.0.interactivity()
    }
}
impl StatefulInteractiveElement for StatefulButton {}
pub(crate) trait ButtonA11y {
    fn aria_selected(self, selected: bool) -> Self;
}
impl ButtonA11y for Button {
    fn aria_selected(self, selected: bool) -> Self {
        StatefulButton(self).aria_selected(selected).0
    }
}

#[derive(PartialEq, Eq)]
struct TerminalRowStatus {
    status: crate::terminal::SessionStatus,
    title: Option<String>,
    last_exit: Option<i32>,
}

pub(crate) struct LiveTerminal {
    pub(crate) checkout_id: String,
    pub(crate) view: Entity<TerminalView>,
    pub(crate) shell: Arc<OwnedShell>,
}

/// A terminal that is about to be opened.
///
/// The request carries the program, arguments and checkout until its shell starts.
pub(crate) struct TerminalRequest {
    /// The session's id.
    pub(crate) id: String,
    /// The checkout it belongs to.
    pub(crate) checkout_id: String,
    /// The name its row wears.
    pub(crate) name: String,
    /// Where it starts.
    pub(crate) cwd: PathBuf,
    /// The program to run.
    ///
    /// `None` is the person's own login shell, which the session starts with
    /// the flag a login shell takes.
    pub(crate) program: Option<PathBuf>,
    /// The arguments it runs with.
    ///
    /// `None` leaves the session's own default. A program's arguments are
    /// handed to the process as arguments and are never a string a shell
    /// reads, so nothing in them can become a command.
    pub(crate) args: Option<Vec<String>>,
    /// What kind of session this is.
    pub(crate) session_type: SessionType,
    /// The navigation revision the request was made under.
    pub(crate) revision: u64,
}
pub(crate) struct Rename {
    pub(crate) id: String,
    pub(crate) input: Entity<InputState>,
    _subscription: Subscription,
}

/// The workspace window.
///
/// Its state is split across this crate's modules by what a reader is looking
/// at — the sidebar, the crumb line, the worktree dialogs — so every field is
/// reachable from all of them. Splitting the *code* is not the same as
/// splitting the *state*: there is one window, and it has one navigation
/// projection, one terminal registry and one set of dialogs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum InspectorTab {
    #[default]
    Files,
    Changes,
}

pub(crate) type PendingDocumentTransition =
    Box<dyn FnOnce(&mut TerminalWindow, &mut Window, &mut Context<TerminalWindow>) + 'static>;

#[derive(Clone, Copy)]
enum CloseAction {
    Window,
    Application,
}

/// What the centre pane is showing when it is not showing a terminal.
///
/// Two things, and they are not the same thing: a file being read is a
/// preview, and a change being read is a diff. A row that says which one it
/// is the way a person knows the pane is not on a terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewKind {
    Preview,
    Diff,
}

/// The view the centre pane was last on.
///
/// Kept when the pane leaves it: a click on a terminal is a navigation and
/// not a close, so the row that names the file that was open is the way back
/// to it. It is window state, like the document itself, and is never written
/// to disk.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ViewPin {
    pub(crate) checkout_id: String,
    pub(crate) kind: ViewKind,
    /// The file the view is about, when it is about one file.
    pub(crate) path: Option<String>,
}

pub(crate) struct DocumentPane {
    pub(crate) document_errors: HashMap<(String, String), String>,
    pub(crate) open_document: Option<(String, DocumentPreview)>,
    pub(crate) document_target: Option<(String, String)>,
    pub(crate) document_view: Option<crate::document::DocumentView>,
    /// The pictures the document pane has admitted, and this window's claims
    /// on them.
    ///
    /// The application keeps a decoded picture until it is told otherwise, so
    /// a document that is replaced or closed has to give up the pictures it
    /// was showing. See `document::assets`.
    pub(crate) document_assets: crate::document::assets::DocumentAssets,
    pub(crate) pending_document_transition: Option<PendingDocumentTransition>,
    pub(crate) document_transition_prompted: bool,
    /// The formatter the document pane runs, when a test supplies one.
    ///
    /// Production asks the person's own Prettier for it, by name on PATH. A
    /// test that needs a decided answer names its own executable here, so what
    /// the test proves is the app's answer to a formatter and not whether the
    /// machine running the test happens to have Prettier installed.
    #[cfg(test)]
    pub(crate) formatter_command: Option<PathBuf>,
    /// File-local syntax choices, kept only for this window's lifetime.
    pub(crate) document_language_overrides: HashMap<String, String>,
    pub(crate) document_grammar_open: bool,
    /// Which row of the grammar menu the keyboard is on, counted over the rows
    /// the search left rather than over every grammar.
    pub(crate) document_grammar_highlight: usize,
    pub(crate) document_grammar_query_watch: Option<Subscription>,
    /// The window's claim on the Return key while the grammar menu is open.
    ///
    /// A popover treats Return as "close me", and the menu's own search field
    /// swallows it before either, so a menu that answered Return from a key
    /// listener would be closed without a row ever being chosen. An
    /// interceptor is the one place that runs before both. It is held here so
    /// it lives as long as the window does.
    _grammar_enter: Subscription,
    /// The grammar menu's search field, held while the menu is open so the
    /// keyboard can ask it what it says.
    pub(crate) document_grammar_query: Option<Entity<InputState>>,
    /// What the search field said last time it was read, so a `Change` that
    /// changed nothing does not send the keyboard back to the top of the list.
    pub(crate) document_grammar_query_seen: String,
    pub(crate) document_request: u64,
}

pub(crate) struct FilesPanel {
    /// Line counts per checkout, absent when nothing was counted yet.
    ///
    /// Absent means "not counted", never "no changes": a checkout Git could
    /// not be asked about draws nothing rather than a confident zero.
    pub(crate) diff_totals: HashMap<String, DiffTotals>,
    pub(crate) diff_refresh_running: bool,
    pub(crate) diff_refresh_again: bool,
    pub(crate) file_entries: HashMap<(String, String), Vec<muster_core::files::FileEntry>>,
    pub(crate) expanded_files: HashSet<(String, String)>,
    pub(crate) tree_sticky_scroll: bool,
    pub(crate) file_loading: HashSet<(String, String)>,
    /// Failures from listing a directory. A read of a file's contents is a
    /// different operation with a different way back, so it owns its own
    /// failures: one key, one owner, and Retry does what actually failed.
    pub(crate) file_errors: HashMap<(String, String), String>,
    /// What the opener said about a file or a folder of a checkout that would not
    /// open, keyed by the `(checkout, path)` that was asked for. Kept rather than
    /// logged because the alternative is a gesture that appears to have done
    /// nothing, and drawn under the tree because that is where the row that
    /// asked is. A link is not filed here: it is read in the document pane, so
    /// its refusal belongs in the window's own toast stack.
    pub(crate) external_notices: HashMap<(String, String), String>,
    /// How wide a name is at a size, remembered: the tree is measured every
    /// frame it draws and a name is asked once.
    pub(crate) measured_widths: WidthCache,
    pub(crate) selected_file: HashMap<String, String>,
    pub(crate) file_request: HashMap<(String, String), u64>,
    pub(crate) inspector_tab: InspectorTab,
    pub(crate) review_notes_collapsed: bool,
    pub(crate) git_status: HashMap<String, navigation::GitStatus>,
    /// Each checkout's changed files by path, for the file tree.
    ///
    /// Built with the status it indexes and dropped with it, so the tree reads one
    /// row's answer in a hash lookup rather than walking every changed file in the
    /// workspace to find it. A refresh that failed keeps the answer the window
    /// already had, and this is that answer indexed.
    pub(crate) status_index: HashMap<String, crate::inspector::StatusIndex>,
    pub(crate) git_status_errors: HashMap<String, String>,
    pub(crate) git_status_request: HashMap<String, u64>,
    pub(crate) git_status_running: HashSet<String>,
    pub(crate) git_diff: HashMap<(String, String), navigation::FileDiff>,
    pub(crate) git_diff_errors: HashMap<(String, String), String>,
    pub(crate) git_diff_request: HashMap<(String, String), u64>,
    /// The diff reads this window still wants, and how many are running.
    pub(crate) diff_queue: crate::inspector::DiffQueue,
    pub(crate) next_file_request: u64,
}

pub(crate) struct TerminalsState {
    pub(crate) terminals: HashMap<String, LiveTerminal>,
    /// What a terminal follows when the work it is doing moves to another worktree.
    pub(crate) follow_worktree: FollowWorktree,
    /// What the follow logic remembers about each terminal.
    pub(crate) follow_states: HashMap<String, crate::follow::FollowState>,
    /// The completion cursor of each session the follow logic has read.
    pub(crate) follow_cursors: HashMap<String, crate::follow::SessionFollow>,
    pub(crate) follow_revision: u64,
    pub(crate) follow_enabled_at: i64,
    pub(crate) follow_task: Option<crate::follow::FollowTask>,
    pub(crate) owner: Arc<SessionOwner>,
    pub(crate) latest_terminal_request: Option<String>,
}

pub(crate) struct DiffPane {
    pub(crate) open_diff: Option<(String, Option<String>)>,
    pub(crate) expanded_diffs: HashSet<(String, String)>,
    /// The delimited file whose diff is read as a table rather than as a patch.
    ///
    /// The diff of a `.csv` is a patch of lines that are whole records, so it
    /// reads as a wall of wrapped text in which no column lines up. The path is
    /// here rather than a flag because a flag would follow the pane from one file
    /// to the next, and a file that is not a table has no table to show.
    pub(crate) diff_table_preview: Option<String>,
    /// The grid the table diff keeps its offsets and measured widths in.
    pub(crate) diff_table_grid: crate::table::Grid,
    /// What the grid and the comparison below were built for, so a newer change
    /// set starts a fresh grid rather than scrolling one that describes another
    /// file.
    pub(crate) diff_table_key: String,
    /// The comparison the table diff draws, and the columns it draws it under.
    ///
    /// Aligning two tables is the expensive part of reading a change as a table,
    /// and it is the same answer for the same two sources: computing it again
    /// for every frame would be the work repeated for a result already known.
    pub(crate) diff_table_comparison:
        Option<(Vec<String>, std::sync::Arc<muster_core::csv::TableDiff>)>,
    pub(crate) diff_view: Option<crate::diff::DiffView>,
    /// What the change set on screen is measured from.
    ///
    /// The branch's own changes since it left the default branch, its changes since it
    /// left another branch, or the change set `git status` reports about the files on
    /// disk. Every change list and every diff in this window is read against it, so
    /// choosing another one is a request to read them again rather than a change to what
    /// is already on screen.
    pub(crate) diff_origin: navigation::DiffOrigin,
    /// A checkout row click waiting for Git to say whether there is a change set.
    pub(crate) pending_row_choice: Option<crate::diff::RowChoice>,
}

pub(crate) struct Interaction {
    pub(crate) toasts: crate::toast::ToastStack,
    pub(crate) opening: bool,
    pub(crate) open_repo_menu: Option<String>,
    /// Which crumb's menu is open, so opening one crumb closes the others.
    pub(crate) open_crumb: Option<Crumb>,
    pub(crate) closing: bool,
    pub(crate) closing_sessions: std::collections::HashSet<String>,
    pub(crate) removing_checkouts: HashSet<String>,
    pub(crate) editing: Option<Rename>,
    pub(crate) sidebar_drag: Option<SidebarDrag>,
    pub(crate) suppress_sidebar_click: bool,
}

pub(crate) struct Dialogs {
    pub(crate) worktree: Option<WorktreeDraft>,
    pub(crate) worktree_removal: Option<WorktreeRemovalDraft>,
    /// The directory being typed, for the machines whose picker cannot open.
    pub(crate) open_directory: Option<OpenDirectoryDraft>,
    /// The preferences panel's own draft, while it is open.
    ///
    /// A field rather than part of `Navigation`, because a preference is not workspace state
    /// and the file it is written to is not the one navigation is persisted to.
    pub(crate) settings: Option<crate::settings::SettingsDraft>,
    /// Why the panel has nowhere to write, when that is what stopped it opening.
    pub(crate) settings_error: Option<String>,
    pub(crate) command_palette: Option<crate::command_palette::OpenPalette>,
}

pub(crate) struct WindowFrame {
    pub(crate) resize: Entity<ResizableState>,
    /// The horizontal group of the one-column layout: the column that holds
    /// the sidebar and the Files panel, and the body beside it.
    ///
    /// Its own state, apart from the two-panel layout's, so each layout keeps
    /// the widths it was left at.
    pub(crate) merged_resize: Entity<ResizableState>,
    /// The vertical group inside that column: the sidebar above, the Files
    /// panel below it.
    pub(crate) column_resize: Entity<ResizableState>,
    workspace_focus: gpui_kit::FocusHandle,
    pub(crate) files_panel_focus: gpui_kit::FocusHandle,
    pub(crate) scroll: ScrollHandle,
    /// The window's tooltips: what a trigger waited for, and what it wears.
    pub(crate) tooltips: Entity<Tooltips>,
    /// Where the file tree is scrolled to.
    ///
    /// Its own, apart from the sidebar's, because two things read it that nothing else
    /// writes: the folder stack has to know which row is on screen, and a click on one
    /// of those folders has to bring it back into view.
    pub(crate) files_scroll: ScrollHandle,
    /// The whole Changes body, not either virtual list inside it.
    pub(crate) changes_scroll: ScrollHandle,
    pub(crate) focus_pending: bool,
    /// Whether the platform is presenting this window's frames.
    ///
    /// From the visibility observer rather than from a frame: a hidden window
    /// is not asked to draw, so reading it during render would pin it at
    /// whatever it last was.
    pub(crate) visible: bool,
    /// Injected-session tests exercise the same view/focus path without touching
    /// the person's state file, directory picker or session ownership.
    pub(crate) injected: bool,
    pub(crate) appearance: muster_core::settings::AppearanceSettings,
    pub(crate) system_material: crate::material::Material,
    pub(crate) material: crate::material::Material,
    #[cfg(target_os = "macos")]
    pub(crate) display_watch: Option<Task<()>>,
    pub(crate) _maintenance: Option<Task<()>>,
    /// Keeps the visibility observer registered for this window's life.
    pub(crate) _visibility: Subscription,
    /// Keeps the window's bounds observer registered for this window's life.
    pub(crate) _window_bounds: Subscription,
    /// The window's own size, and whether it was maximized, as it was left.
    ///
    /// The window's own and not the workspace's: it is kept in its own file,
    /// so the workspace file's shape does not change because the window was
    /// resized.
    window_geometry: WindowGeometry,
    /// Where the window's own size is kept.
    ///
    /// Absent when the app has nowhere to keep it.
    window_state_path: Option<PathBuf>,
    /// The window's own size, as it was the last time the panels were drawn.
    ///
    /// The panels' group rescales its slots when the window is resized, so a
    /// window that changed size is the thing that has to be read back.
    viewport: Size<Pixels>,
}

pub(crate) struct AgentWatch {
    /// What the OpenCode service says about its sessions and agents.
    ///
    /// Read in the background and drawn in the panel: a row says what its session is
    /// doing, and a review round is sent to one of the sessions this names.
    pub(crate) agent: crate::agent_watch::AgentState,
    /// The watch that reads the OpenCode service, for this window's life.
    pub(crate) _agent_watch: Option<Task<()>>,
    /// Where the OpenCode service registers itself, which is where the removal guard
    /// looks for it.
    ///
    /// The same home the service watch reads, resolved once when the window opens: a
    /// test may point it at another home so the guard can be driven against a service
    /// of its own.
    pub(crate) service_home: Option<PathBuf>,
}

pub struct TerminalWindow {
    pub(crate) navigation: Navigation,
    pub(crate) document_pane: DocumentPane,
    pub(crate) terminals_state: TerminalsState,
    pub(crate) files_panel: FilesPanel,
    pub(crate) diff_pane: DiffPane,
    pub(crate) interaction: Interaction,
    /// The view the centre pane was last on, kept when the pane leaves it.
    ///
    /// The sidebar draws it as a row, so the panel says which file the pane
    /// is on rather than leaving a terminal marked while a file is read.
    pub(crate) view_pin: Option<ViewPin>,
    pub(crate) review: crate::review::ReviewState,
    pub(crate) agent_watch: AgentWatch,
    pub(crate) dialogs: Dialogs,
    pub(crate) membership_revision: u64,
    /// What the person last said this window should show.
    ///
    /// A checkout row cannot tell a dirty checkout from a clean one until Git
    /// answers, and the answer arrives after the click. Every path that
    /// replaces what the window shows clears the document first, so that is
    /// where this moves, and a decision made from a late answer is dropped when
    /// this no longer carries it.
    pub(crate) view_intent: u64,
    pub(crate) frame: WindowFrame,
}

/// Ephemeral authorization for one removal attempt, never persisted.
struct RemovalCheck {
    request_id: u64,
    root: String,
    checkout: muster_core::workspace::Checkout,
    identities: Vec<(u64, u64)>,
}

impl RemovalCheck {
    /// The authorization for one removal attempt, taken from what the workspace
    /// says now.
    ///
    /// The worktree it names is the one the request was made for, and the
    /// identities are the directories' own, so a later check can tell that
    /// they are still the same directories.
    fn authorize(
        navigation: &Navigation,
        draft: &WorktreeRemovalDraft,
        request_id: u64,
        id: &str,
    ) -> Result<RemovalCheck, String> {
        let repo = navigation
            .repos
            .iter()
            .find(|repo| repo.id == draft.repo_id)
            .ok_or("This repository is no longer open.")?;
        let checkout = repo
            .checkouts
            .iter()
            .find(|checkout| checkout.id == id)
            .ok_or("This worktree is no longer open.")?
            .clone();
        let canonical_path = &navigation
            .checkout(id)
            .ok_or("The worktree is unavailable.")?
            .canonical_path;
        Ok(RemovalCheck {
            request_id,
            root: repo.root.clone(),
            checkout,
            identities: RemovalCheck::identities(&repo.root, canonical_path)?,
        })
    }

    fn identities(root: &str, checkout: &str) -> Result<Vec<(u64, u64)>, String> {
        use std::os::unix::fs::MetadataExt;
        [root, checkout]
            .into_iter()
            .map(|path| {
                let metadata = std::fs::symlink_metadata(path)
                    .map_err(|error| format!("Could not verify worktree identity: {error}"))?;
                if !metadata.is_dir()
                    || metadata.file_type().is_symlink()
                    || Path::new(path).canonicalize().ok().as_deref() != Some(Path::new(path))
                {
                    return Err("The worktree is no longer a real canonical directory.".into());
                }
                Ok((metadata.dev(), metadata.ino()))
            })
            .collect()
    }
}

impl Interaction {
    pub(crate) fn cancel_sidebar_drag(&mut self) {
        if self.sidebar_drag.take().is_some() {
            self.suppress_sidebar_click = true;
        }
    }

    /// All insertion indices exclude the dragged session, just like the final list.
    pub(crate) fn sidebar_drop_slot(
        &self,
        navigation: &Navigation,
        checkout_id: &str,
        index: usize,
    ) -> usize {
        let source_index = self
            .sidebar_drag
            .as_ref()
            .filter(|drag| drag.started)
            .and_then(|drag| {
                let SidebarDragKind::Terminal {
                    session_id,
                    source_checkout,
                } = &drag.kind
                else {
                    return None;
                };
                if source_checkout != checkout_id {
                    return None;
                }
                navigation.checkout(checkout_id).and_then(|checkout| {
                    checkout
                        .sessions
                        .iter()
                        .position(|session| session.id == *session_id)
                })
            });
        index - usize::from(source_index.is_some_and(|source| source < index))
    }

    fn sidebar_drop_target_at(
        &self,
        navigation: &Navigation,
        position: Point<Pixels>,
        rows: &Rc<RefCell<Vec<SidebarRowBounds>>>,
    ) -> Option<SidebarDropTarget> {
        let drag = self.sidebar_drag.as_ref()?;
        let rows = rows.borrow();
        let row = rows.iter().find(|row| {
            position.x >= row.bounds.left()
                && position.x <= row.bounds.right()
                && position.y >= row.bounds.top()
                && position.y <= row.bounds.bottom()
        })?;
        let target = match &row.region {
            SidebarDropRegion::Insertion { checkout_id, index } => SidebarDropTarget::Terminal {
                checkout_id: checkout_id.clone(),
                index: *index,
            },
            SidebarDropRegion::Append { checkout_id, index } => SidebarDropTarget::Terminal {
                checkout_id: checkout_id.clone(),
                index: self.sidebar_drop_slot(navigation, checkout_id, *index),
            },
            SidebarDropRegion::Session { checkout_id, index } => SidebarDropTarget::Terminal {
                checkout_id: checkout_id.clone(),
                index: self.sidebar_drop_slot(
                    navigation,
                    checkout_id,
                    index + usize::from(position.y >= row.bounds.center().y),
                ),
            },
            SidebarDropRegion::Workdir { index } => {
                // The pointer's half of the heading says whether the workdir
                // lands above the heading or below it. The boundary is the
                // place between two workdirs, and a workdir is a whole block:
                // its heading and everything under it.
                SidebarDropTarget::Workdir {
                    boundary: index + usize::from(position.y >= row.bounds.center().y),
                }
            }
        };
        match (&drag.kind, target) {
            (SidebarDragKind::Workdir { repo_id }, SidebarDropTarget::Workdir { boundary }) => {
                // A boundary that moves nothing is not a target: the workdir
                // is already there, or the home workdir would be pushed down.
                navigation.workdir_slot(repo_id, boundary)?;
                Some(SidebarDropTarget::Workdir { boundary })
            }
            (SidebarDragKind::Terminal { .. }, target) => {
                let SidebarDropTarget::Terminal { checkout_id, index } = &target else {
                    return None;
                };
                let checkout = navigation.checkout(checkout_id)?;
                let SidebarDragKind::Terminal {
                    session_id,
                    source_checkout,
                } = &drag.kind
                else {
                    return None;
                };
                if checkout.is_missing
                    || navigation.archived.contains(checkout_id)
                    || self.removing_checkouts.contains(checkout_id)
                    || self.removing_checkouts.contains(source_checkout)
                    || (checkout_id == source_checkout
                        && !checkout
                            .sessions
                            .iter()
                            .any(|session| session.id != *session_id))
                {
                    return None;
                }
                if checkout_id == source_checkout
                    && checkout
                        .sessions
                        .iter()
                        .position(|session| session.id == *session_id)
                        == Some(*index)
                {
                    return None;
                }
                Some(target)
            }
            _ => None,
        }
    }
}

impl FilesPanel {
    fn diff_checkout_paths(navigation: &Navigation) -> Vec<(String, String)> {
        navigation
            .repos
            .iter()
            .filter(|repo| repo.kind == RepoKind::Git)
            .flat_map(|repo| &repo.checkouts)
            .filter(|checkout| !checkout.is_missing && !navigation.archived.contains(&checkout.id))
            .map(|checkout| (checkout.id.clone(), checkout.path.clone()))
            .collect()
    }

    /// The checkouts this window should be counting, each with the repository
    /// it belongs to and the path it was last known to be at.
    ///
    /// The open checkout is counted first: it is the one a person is looking
    /// at, so it is the one that must survive a sweep that runs out of time.
    fn diff_checkout_work(
        navigation: &Navigation,
        diff: Option<&str>,
        scope: CountScope,
    ) -> Vec<CountWork> {
        let active = navigation.active_checkout.as_deref();
        let mut work = Vec::new();
        for repo in &navigation.repos {
            if repo.kind != RepoKind::Git {
                continue;
            }
            // Snapshot only repositories with selected work, once per sweep.
            let mut snapshot = None;
            for checkout in &repo.checkouts {
                if checkout.is_missing || navigation.archived.contains(&checkout.id) {
                    continue;
                }
                let id = checkout.id.as_str();
                if scope == CountScope::Focused && active != Some(id) && diff != Some(id) {
                    continue;
                }
                let shared = snapshot.get_or_insert_with(|| Arc::new(repo.clone()));
                work.push((checkout.id.clone(), Arc::clone(shared), checkout.clone()));
            }
        }
        if let Some(open) = active
            && let Some(index) = work.iter().position(|(id, ..)| id == open)
        {
            work.swap(0, index);
        }
        work
    }

    fn prune_checkout_caches(
        &mut self,
        navigation: &Navigation,
        scope: CountScope,
        work: &[CountWork],
    ) {
        if scope == CountScope::All {
            self.diff_totals
                .retain(|id, _| work.iter().any(|(checkout_id, ..)| checkout_id == id));
        }
        let present = |id: &String| navigation.checkout(id).is_some();
        self.git_status.retain(|id, _| present(id));
        self.status_index.retain(|id, _| present(id));
        self.git_status_errors.retain(|id, _| present(id));
        self.git_status_request.retain(|id, _| present(id));
    }

    fn update_diff_totals(
        &mut self,
        navigation: &Navigation,
        totals: Vec<(String, String, Result<DiffTotals, String>)>,
    ) -> bool {
        let mut changed = false;
        for (id, path, total) in totals {
            let is_current = !navigation.archived.contains(&id)
                && navigation
                    .checkout(&id)
                    .is_some_and(|checkout| !checkout.is_missing && checkout.path == path);
            if !is_current {
                continue;
            }
            match total {
                Ok(total) => {
                    changed |= self.diff_totals.insert(id, total) != Some(total);
                }
                Err(error) => {
                    log::debug!("muster: {path}: {error}");
                    changed |= self.diff_totals.remove(&id).is_some();
                }
            }
        }
        changed
    }
}

impl LiveTerminal {
    fn needs_close_confirmation(&self) -> bool {
        let status = self.shell.session.status();
        status.foreground.running
            || status.poll_error.is_some()
            || matches!(status.shell, ShellState::Unknown)
    }
}

impl TerminalsState {
    /// Inactive shells can change their title or exit status without waking the window.
    fn rows_changed(&self, previous: &mut HashMap<String, TerminalRowStatus>) -> bool {
        let terminals = &self.terminals;
        let mut changed = previous.len() != terminals.len();
        previous.retain(|id, _| terminals.contains_key(id));
        for (id, terminal) in terminals {
            let session = &terminal.shell.session;
            let current = TerminalRowStatus {
                status: session.status(),
                title: session.title(),
                last_exit: session.last_command_exit(),
            };
            if previous.get(id) != Some(&current) {
                previous.insert(id.clone(), current);
                changed = true;
            }
        }
        changed
    }

    fn exited_ids(&self, closing: &HashSet<String>) -> Vec<String> {
        self.terminals
            .iter()
            .filter(|(id, terminal)| {
                !closing.contains(*id)
                    && matches!(
                        terminal.shell.session.status().shell,
                        ShellState::Exited { .. }
                    )
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn needs_close_confirmation(&self) -> bool {
        self.terminals
            .values()
            .any(LiveTerminal::needs_close_confirmation)
    }

    /// Whether a shell of this window is working in this checkout.
    ///
    /// The sidebar's list of rows cannot answer it: a session may be waiting
    /// for its shell, and a checkout keeps the sessions it was opened with
    /// whether their terminal is still open or not.
    fn checkout_has_activity(&self, navigation: &Navigation, checkout_id: &str) -> bool {
        navigation
            .checkout(checkout_id)
            .is_some_and(|checkout| !checkout.sessions.is_empty())
            || navigation
                .pending
                .values()
                .any(|pending| pending == checkout_id)
            || self
                .terminals
                .values()
                .any(|terminal| terminal.checkout_id == checkout_id)
    }

    /// Whether a live Pi process is working in this checkout.
    ///
    /// The operating system's own answer, asked of every PTY this window owns.
    /// The sidebar's list of terminals cannot answer it: a terminal may be
    /// closed, or moved to another worktree, while the program it started keeps
    /// running in the directory it was started in. A worktree removed under a
    /// running Pi is a worktree somebody loses work in.
    fn checkout_has_running_pi(&self, checkout: &Path) -> bool {
        let Ok(processes) = self.owner.backend().pi_process_locations() else {
            // The operating system would not say at all. Fail closed: a
            // worktree that stays is a nuisance, and a worktree that goes
            // under a running process is a loss.
            return true;
        };
        processes.iter().any(|(_, directory)| {
            muster_core::pi::protects_checkout(directory.as_deref(), checkout)
        })
    }
}

impl AgentWatch {
    /// Whether this app has already seen an OpenCode session working in this directory.
    ///
    /// The record of what the last read said, and what makes an unreadable service a
    /// refusal rather than a stale "idle": a session that was working a moment ago may
    /// still be working now, and nothing has said otherwise.
    fn protects_checkout(&self, checkout: &Path) -> bool {
        self.agent.protects_directory(checkout)
    }
}

impl WindowFrame {
    /// Watch whether the platform is presenting this window, and repaint on the
    /// way back in.
    ///
    /// Returning to a minimised window is the moment the numbers, the worktree
    /// list and the terminal rows are most likely to be out of date, and it is
    /// also the moment nothing else in this crate would ask for a frame.
    fn observe_visibility(&mut self, window: &Window, cx: &mut Context<TerminalWindow>) {
        let weak = cx.weak_entity();
        self._visibility = window.observe_window_visibility(move |visibility, _, cx| {
            let _ = weak.update(cx, |app, cx| {
                app.frame.visible = visibility.is_visible();
                cx.notify();
            });
        });
        self.visible = window.is_visible();
    }

    /// Watch the window's own size, and keep it while the window is there.
    ///
    /// The size the window is left at is the size the next launch opens at, so
    /// it is read when the window's bounds change.
    fn observe_window_geometry(&mut self, window: &mut Window, cx: &mut Context<TerminalWindow>) {
        self._window_bounds = cx.observe_window_bounds(window, |app, window, _| {
            app.frame.record_window_geometry(window);
        });
    }

    /// Keep the window's own size, and so in the window's own file.
    ///
    /// The size kept is the windowed one: a maximized window's own bounds are
    /// the screen's, so the size it had before it was maximized is what is
    /// kept, and a window that is left maximized comes back maximized and comes
    /// back to that size when it is un-maximized.
    fn record_window_geometry(&mut self, window: &Window) {
        self.window_geometry = window_geometry(window, self.window_geometry);
    }

    /// Keep the window's own size, so the next launch opens at it.
    ///
    /// The file is the window's own and not the workspace's: the workdirs on
    /// the panel are the workspace's, and the window's frame is not.
    fn save_window_geometry(&self) {
        let Some(path) = self.window_state_path.as_ref() else {
            return;
        };
        if let Err(error) = muster_core::window::save(path, &self.window_geometry) {
            log::error!("window state save failed: {error}");
        }
    }
}

impl TerminalWindow {
    fn empty(backend: Arc<TerminalBackend>, owns_backend: bool, cx: &mut Context<Self>) -> Self {
        // This window is where the app menu's own Quit is asked of, which is
        // why it names itself to the application as it is built.
        let workspace = cx.weak_entity();
        cx.set_global(WorkspaceWindow(workspace));
        let grammar_enter = {
            let weak = cx.weak_entity();
            cx.intercept_keystrokes(move |event, window, cx| {
                if event.keystroke.key != "enter" {
                    return;
                }
                let _ = weak.update(cx, |app, cx| {
                    if app.document_pane.document_grammar_open {
                        app.confirm_document_grammar(window, cx);
                        cx.stop_propagation();
                    }
                });
            })
        };
        Self {
            navigation: Navigation::new(),
            dialogs: Dialogs {
                worktree: None,
                worktree_removal: None,
                open_directory: None,
                settings: None,
                settings_error: None,
                command_palette: None,
            },
            terminals_state: TerminalsState {
                terminals: HashMap::new(),
                follow_worktree: FollowWorktree::default(),
                follow_states: HashMap::new(),
                follow_cursors: HashMap::new(),
                follow_revision: 0,
                follow_enabled_at: muster_core::opencode::now_millis(),
                follow_task: None,
                owner: SessionOwner::new(backend, owns_backend),
                latest_terminal_request: None,
            },
            files_panel: FilesPanel {
                diff_totals: HashMap::new(),
                diff_refresh_running: false,
                diff_refresh_again: false,
                file_entries: HashMap::new(),
                expanded_files: HashSet::new(),
                tree_sticky_scroll: muster_core::settings::UiSettings::default().tree_sticky_scroll,
                file_loading: HashSet::new(),
                file_errors: HashMap::new(),
                external_notices: HashMap::new(),
                measured_widths: HashMap::new(),
                selected_file: HashMap::new(),
                file_request: HashMap::new(),
                inspector_tab: InspectorTab::Files,
                review_notes_collapsed: false,
                git_status: HashMap::new(),
                status_index: HashMap::new(),
                git_status_errors: HashMap::new(),
                git_status_request: HashMap::new(),
                git_status_running: HashSet::new(),
                git_diff: HashMap::new(),
                git_diff_errors: HashMap::new(),
                git_diff_request: HashMap::new(),
                diff_queue: Default::default(),
                next_file_request: 0,
            },
            document_pane: DocumentPane {
                document_errors: HashMap::new(),
                open_document: None,
                document_target: None,
                document_view: None,
                document_assets: crate::document::assets::DocumentAssets::new(),
                pending_document_transition: None,
                document_transition_prompted: false,
                #[cfg(test)]
                formatter_command: None,
                document_language_overrides: HashMap::new(),
                document_grammar_open: false,
                document_grammar_highlight: 0,
                document_grammar_query_watch: None,
                _grammar_enter: grammar_enter,
                document_grammar_query: None,
                document_grammar_query_seen: String::new(),
                document_request: 0,
            },
            diff_pane: DiffPane {
                open_diff: None,
                expanded_diffs: HashSet::new(),
                diff_table_preview: None,
                diff_table_grid: crate::table::Grid::new(),
                diff_table_key: String::new(),
                diff_table_comparison: None,
                diff_view: None,
                diff_origin: navigation::DiffOrigin::DefaultBranch,
                pending_row_choice: None,
            },
            view_pin: None,
            review: crate::review::ReviewState::default(),
            agent_watch: AgentWatch {
                agent: crate::agent_watch::AgentState::default(),
                _agent_watch: None,
                service_home: crate::agent_watch::home_directory(),
            },
            interaction: Interaction {
                toasts: crate::toast::ToastStack::default(),
                opening: false,
                open_repo_menu: None,
                open_crumb: None,
                closing: false,
                closing_sessions: Default::default(),
                removing_checkouts: Default::default(),
                editing: None,
                sidebar_drag: None,
                suppress_sidebar_click: false,
            },
            membership_revision: 0,
            view_intent: 0,
            frame: WindowFrame {
                resize: cx.new(|_| ResizableState::default()),
                merged_resize: cx.new(|_| ResizableState::default()),
                column_resize: cx.new(|_| ResizableState::default()),
                workspace_focus: cx.focus_handle(),
                files_panel_focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                tooltips: cx.new(Tooltips::new),
                files_scroll: ScrollHandle::new(),
                changes_scroll: ScrollHandle::new(),
                focus_pending: true,
                visible: true,
                injected: false,
                appearance: Default::default(),
                system_material: crate::material::Material::Graphite,
                material: crate::material::Material::Graphite,
                #[cfg(target_os = "macos")]
                display_watch: None,
                _maintenance: None,
                _visibility: Subscription::new(|| {}),
                _window_bounds: Subscription::new(|| {}),
                window_geometry: WindowGeometry::default(),
                window_state_path: None,
                viewport: size(px(0.), px(0.)),
            },
        }
    }

    pub fn new(window: &mut Window, geometry: WindowGeometry, cx: &mut Context<Self>) -> Self {
        let mut app = Self::empty(Arc::new(TerminalBackend::default()), true, cx);
        // The size the window was left at is the size it opens at, and the
        // size it comes back to when it is un-maximized.
        app.frame.window_geometry = geometry;
        app.frame.window_state_path = muster_core::window::state_path().ok();
        OWNERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Arc::downgrade(&app.terminals_state.owner));
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |app, cx| app.request_window_close(window, cx));
            false
        });
        app.frame.observe_visibility(window, cx);
        app.frame.observe_window_geometry(window, cx);
        app.interaction.opening = true;
        let cwd = working_directory();
        let worker = cx
            .background_executor()
            .spawn(async move { restore_navigation(&cwd) });
        cx.spawn_in(window, async move |view, cx| {
            let loaded = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.interaction.opening = false;
                if let Some(error) = loaded.errors.first().cloned() {
                    app.push_error(error, cx);
                }
                app.navigation = loaded.navigation;
                // The panels were drawn at the default sizes while the
                // workspace was opening, so the sizes the file holds have to
                // be given to them again.
                app.reset_panel_sizes(cx);
                app.refresh_diff_totals(cx);
                if let Some(path) = loaded.state_path {
                    if let Some(error) = loaded.workspace_error {
                        app.offer_workspace_recovery(path, error, window, cx);
                    } else {
                        app.start_workspace_writer(path, cx);
                    }
                }
                if let Some(id) = app.navigation.active_checkout.clone() {
                    app.request_terminal(&id, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        app.start_maintenance(cx);
        app.start_agent_watch(cx);
        app.terminals_state.follow_worktree = follow_setting();
        app
    }

    fn start_workspace_writer(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match StateWriter::new(path) {
            Ok(writer) => {
                self.terminals_state.owner.install_writer(Some(writer));
                self.persist();
            }
            Err(error) => self.push_error(error, cx),
        }
    }

    fn offer_workspace_recovery(
        &self,
        path: PathBuf,
        error: WorkspaceLoadError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !error.can_back_up {
            crate::confirmation::ask(
                window, cx, "Couldn’t load the workspace",
                format!("{}\n{}\n\nMuster can’t safely back up this file. Workspace changes won’t be saved this session. Check the file and reopen Muster.", path.display(), error.message),
                &[("Don’t save", ButtonVariant::Default), ("Open folder", ButtonVariant::Primary)],
                move |choice, _, cx| {
                    if choice == 1 {
                        cx.reveal_path(&path);
                    }
                },
            );
            return;
        }
        let view = cx.weak_entity();
        crate::confirmation::ask(
            window,
            cx,
            "Couldn’t load the workspace",
            format!(
                "{}\n{}\n\nWorkspace changes won’t be saved unless you start fresh.",
                path.display(),
                error.message
            ),
            &[
                ("Don’t save", ButtonVariant::Default),
                ("Open folder", ButtonVariant::Default),
                ("Start fresh…", ButtonVariant::Primary),
            ],
            move |choice, window, cx| {
                match choice {
                1 => {
                    cx.reveal_path(&path);
                    let _ = view.update(cx, |app, cx| app.offer_workspace_recovery(path, error, window, cx));
                }
                2 => crate::confirmation::ask(
                    window, cx, "Start a new workspace?",
                    "Muster will move the unreadable file into a backup folder next to it and save this session as your new workspace. Your projects and reviews won’t change.",
                    &[("Cancel", ButtonVariant::Default), ("Back up and start fresh", ButtonVariant::Primary)],
                    move |choice, _, cx| {
                        if choice == 1 {
                            let _ = view.update(cx, |app, cx| app.recover_workspace(path, cx));
                        }
                    },
                ),
                _ => {}
            }
            },
        );
    }

    fn recover_workspace(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.interaction.closing {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let writer = match StateWriter::recovering(path, tx) {
            Ok(writer) => writer,
            Err(error) => return self.push_error(error, cx),
        };
        writer.send(self.navigation.persistent_state());
        writer.expedite_pending();
        self.terminals_state.owner.install_writer(Some(writer));
        let worker = cx
            .background_executor()
            .spawn(async move { rx.recv().unwrap_or_else(|error| Err(error.to_string())) });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |app, cx| match result {
                Ok(backup) => {
                    app.push_info(format!("Workspace backed up to {}", backup.display()), cx);
                }
                Err(error) => {
                    app.terminals_state.owner.install_writer(None);
                    app.push_error(error, cx);
                }
            });
        })
        .detach();
    }

    pub fn with_session(
        session: TerminalSession,
        backend: Arc<TerminalBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::empty(backend, false, cx);
        app.frame.injected = true;
        let shell = Arc::new(OwnedShell {
            session: session.clone(),
            metrics: Arc::new(Mutex::new(UNMEASURED_CELL)),
        });
        let id = session.id().to_owned();
        let view = cx.new(|cx| TerminalView::in_workspace(session, shell.metrics.clone(), cx));
        app.attach_refusals(&view, cx);
        app.terminals_state.terminals.insert(
            id.clone(),
            LiveTerminal {
                checkout_id: String::new(),
                view,
                shell: shell.clone(),
            },
        );
        app.navigation.active_session = Some(id);
        app.frame.observe_window_geometry(window, cx);
        window.on_window_should_close(cx, move |_, _| {
            let status = shell.session.status();
            if status.foreground.running || status.poll_error.is_some() {
                return false;
            }
            shell.session.close();
            true
        });
        app
    }

    pub fn terminal(&self) -> Option<&Entity<TerminalView>> {
        self.navigation
            .active_session
            .as_ref()
            .and_then(|id| self.terminals_state.terminals.get(id))
            .map(|terminal| &terminal.view)
    }

    /// Route one terminal view's refusals into this window's toast stack.
    ///
    /// GPUI subscriptions hold a weak window reference; neither entity is kept
    /// alive by the event path. Messages never include the refused payload.
    fn attach_refusals(&mut self, view: &Entity<TerminalView>, cx: &mut Context<Self>) {
        cx.subscribe(view, |app, _, event: &crate::terminal::InputRefused, cx| {
            app.push_error(event.0.clone(), cx);
            cx.notify();
        })
        .detach();
        // A shell that never started is a terminal that cannot be used, and the
        // window says so and closes it rather than leaving a row that leads
        // nowhere.
        let view_id = view.entity_id();
        cx.subscribe(
            view,
            move |app, _, event: &crate::terminal::ShellFailed, cx| {
                app.push_error(event.0.clone(), cx);
                let id = app
                    .terminals_state
                    .terminals
                    .iter()
                    .find(|(_, terminal)| terminal.view.entity_id() == view_id)
                    .map(|(id, _)| id.clone());
                if let Some(id) = id {
                    app.terminals_state.terminals.remove(&id);
                    app.navigation.remove_session(&id);
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// Route one terminal view's links into this window.
    ///
    /// The terminal knows what the line under the pointer says and the window
    /// knows what the checkout holds, so the two meet here: a page is the
    /// browser's and a file is the preview's.
    fn attach_links(
        &mut self,
        view: &Entity<TerminalView>,
        checkout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let checkout_id = checkout_id.to_owned();
        cx.subscribe_in(
            view,
            window,
            move |app, view, event: &crate::terminal::LinkTarget, window, cx| {
                // A bare name is relative to where the shell is sitting, which is
                // the operating system's answer rather than the checkout's.
                let working_directory = view.read_with(cx, |view, _| {
                    view.session().status().working_directory.clone()
                });
                app.open_terminal_link(&checkout_id, event.clone(), working_directory, window, cx);
            },
        )
        .detach();
    }

    /// Open what a terminal line offered under the pointer.
    ///
    /// A page is the browser's and a file is the preview's: the same gesture and
    /// two different places. A file is one this checkout holds, so a path is
    /// resolved through the checkout it belongs to before it is opened.
    fn open_terminal_link(
        &mut self,
        checkout_id: &str,
        target: crate::terminal::LinkTarget,
        working_directory: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            crate::terminal::LinkTarget::Url(url) => self.open_link(url, window, cx),
            crate::terminal::LinkTarget::Path(path) => {
                self.open_terminal_path(checkout_id, path, working_directory, window, cx)
            }
        }
    }

    /// Open the file a terminal printed, in the preview.
    ///
    /// The file has to be one this checkout holds: the name is resolved through
    /// the checkout, and one that leaves it names nothing here. The read is on
    /// the background executor, because it is a question about the disk.
    fn open_terminal_path(
        &mut self,
        checkout_id: &str,
        printed: String,
        working_directory: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((repo, checkout)) = self.document_source(checkout_id) else {
            return;
        };
        let worker = {
            let repo = repo.clone();
            let checkout = checkout.clone();
            cx.background_executor().spawn(async move {
                let Some(relative) = muster_core::files::resolve_printed_path(
                    &repo,
                    &checkout,
                    &printed,
                    working_directory.as_deref(),
                ) else {
                    return Ok::<Option<String>, String>(None);
                };
                let resolved = muster_core::files::external_path(&repo, &checkout, &relative)?;
                // A folder is something to open in another application, not
                // something the preview can draw.
                Ok(resolved.is_file().then_some(relative))
            })
        };
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Some(relative)) = worker.await else {
                return;
            };
            let _ = view.update_in(cx, |app, window, cx| {
                app.request_document(repo, checkout, relative, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn persist(&self) {
        self.terminals_state
            .owner
            .persist(self.navigation.persistent_state());
    }

    /// Move the Files and Changes panel between its own column and the sidebar's.
    ///
    /// One gesture, one state: the panel is either beside the body or under the
    /// sidebar, and the workspace file keeps which one the window was left in.
    pub(crate) fn toggle_panel_layout(&mut self, cx: &mut Context<Self>) {
        self.navigation.panel_layout = match self.navigation.panel_layout {
            PanelLayout::Side => PanelLayout::Below,
            PanelLayout::Below => PanelLayout::Side,
        };
        // The layout that comes up is drawn at the sizes the navigation holds,
        // not at the ones it was last drawn at.
        self.reset_panel_sizes(cx);
        self.persist();
        cx.notify();
    }

    pub(crate) fn hide_files_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.files_panel_visible = false;
        self.reset_panel_sizes(cx);
        self.focus_after_panel_change(window, cx);
        cx.notify();
    }

    pub(crate) fn all_panels_visible(&self) -> bool {
        self.navigation.panels_visible && self.navigation.files_panel_visible
    }

    pub(crate) fn toggle_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let show = !self.all_panels_visible();
        self.navigation.panels_visible = show;
        if show && !self.navigation.files_panel_visible {
            self.navigation.files_panel_visible = true;
            self.reset_panel_sizes(cx);
        }
        self.focus_after_panel_change(window, cx);
        cx.notify();
    }

    fn focus_after_panel_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document_pane.open_document.is_none()
            && self.document_pane.document_target.is_none()
            && self.diff_pane.open_diff.is_none()
        {
            self.focus_terminal(window, cx);
        }
        // A focused control can disappear with the panel. Keep window shortcuts
        // reachable without taking focus from a document or diff.
        if window.focused(cx).is_none() || self.frame.files_panel_focus.contains_focused(window, cx)
        {
            self.frame.workspace_focus.focus(window, cx);
        }
    }

    /// Draw the panels at the sizes the navigation holds.
    ///
    /// A resizable group remembers the size it measured, so a size that
    /// arrives after the group was drawn is ignored: the one the workspace
    /// file holds arrives once the window has opened, and the group would
    /// keep the width it was first drawn at. A fresh group takes the size the
    /// navigation holds instead, which is the size the file keeps.
    fn reset_panel_sizes(&mut self, cx: &mut Context<Self>) {
        self.frame.resize = cx.new(|_| ResizableState::default());
        self.frame.merged_resize = cx.new(|_| ResizableState::default());
        self.frame.column_resize = cx.new(|_| ResizableState::default());
    }

    /// Keep the widths the panels are drawn at in the navigation, and so in the
    /// workspace file.
    ///
    /// A resizable group rescales its slots when the window is resized, so the
    /// width a panel is drawn at is not the width the file keeps unless it is
    /// read back: the group's own resize callback answers a drag, and nothing
    /// answers a window that was resized.
    ///
    /// What is read back is the width the panel is drawn at, and that is the
    /// panel's own limit when the group's size is past it: a group rescales its
    /// slots without regard for the limits the panels declare, so the size it
    /// holds can be one the panel may not take.
    fn record_panel_widths(&mut self, cx: &mut Context<Self>) {
        if self.frame.injected || !self.navigation.panels_visible {
            return;
        }
        let (sidebar, panel) = match self.navigation.panel_layout {
            PanelLayout::Side => {
                let sizes = self.frame.resize.read(cx).sizes();
                (sizes.first().copied(), sizes.get(2).copied())
            }
            PanelLayout::Below => {
                let sizes = self.frame.merged_resize.read(cx).sizes();
                (sizes.first().copied(), None)
            }
        };
        let mut changed = false;
        if let Some(width) = sidebar {
            // A group rescales its slots without regard for the panels' own
            // limits, so the size it holds can be one the panel may not take:
            // the panel is drawn at the limit, and the limit is what the file
            // keeps. A size the panel may not take is not a size it was drawn
            // at, and keeping the old one loses the width the window is drawn
            // at.
            let width = width.as_f32().clamp(240., 500.);
            if width != self.navigation.sidebar_width {
                self.navigation.sidebar_width = width;
                changed = true;
            }
        }
        if let Some(width) = panel {
            let width = width.as_f32().clamp(200., 480.);
            if width != self.navigation.panel_width {
                self.navigation.panel_width = width;
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
    }

    pub(crate) fn request_terminal(
        &mut self,
        checkout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let checkout_id = checkout_id.to_owned();
        self.request_document_transition(
            Box::new(move |app, window, cx| app.request_terminal_now(&checkout_id, window, cx)),
            window,
            cx,
        );
    }

    fn request_terminal_now(
        &mut self,
        checkout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.prepare_terminal(checkout_id, cx) else {
            return;
        };
        self.start_terminal(request, window, cx);
    }

    /// Decides on a terminal in `checkout_id` and reserves its place.
    ///
    /// Nothing is started here. A caller may still have to write something the
    /// program is going to read -- Pi reads a review from a file before it
    /// says anything -- and a terminal that opened with nothing to read would
    /// be a terminal that opened wrong.
    pub(crate) fn prepare_terminal(
        &mut self,
        checkout_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<TerminalRequest> {
        if self.interaction.closing {
            return None;
        }
        if self.interaction.removing_checkouts.contains(checkout_id) {
            self.push_error(
                "This worktree is being removed. Wait before opening a terminal.",
                cx,
            );
            cx.notify();
            return None;
        }
        let checkout = self.navigation.checkout(checkout_id)?;
        if checkout.is_missing || self.navigation.archived.contains(checkout_id) {
            self.push_error("This directory is unavailable.", cx);
            cx.notify();
            return None;
        }
        let cwd = PathBuf::from(&checkout.path);
        let checkout_id = checkout_id.to_owned();
        // Asking for a terminal is the intent to see one, so whatever central
        // view is open now is what the person chose to replace. The token moves
        // here rather than when the shell lands: a preview whose read is still
        // running must not come back after the terminal has taken its place.
        self.clear_document(cx);
        self.diff_pane.open_diff = None;
        let id = format!(
            "native-{}-{}",
            std::process::id(),
            NEXT_SESSION.fetch_add(1, Ordering::Relaxed)
        );
        let revision = self.navigation.revision;
        self.terminals_state.latest_terminal_request = Some(id.clone());
        self.navigation
            .pending
            .insert(id.clone(), checkout_id.clone());
        let name = crate::terminal::login_shell()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "shell".into());
        Some(TerminalRequest {
            id,
            checkout_id,
            name,
            cwd,
            program: None,
            args: None,
            session_type: SessionType::Shell,
            revision,
        })
    }

    /// Starts the terminal a request describes and puts it on the panel.
    ///
    /// The arguments are the program's own: they are handed to the process as
    /// arguments and are never a string a shell reads, so nothing in them can
    /// become a command.
    pub(crate) fn start_terminal(
        &mut self,
        request: TerminalRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TerminalRequest {
            id,
            checkout_id,
            name,
            cwd,
            program,
            args,
            session_type,
            revision,
        } = request;
        // The size of the pane this terminal will be drawn in, which is the size
        // of the terminal already on screen: the shell is told this size before
        // it draws anything, so its first prompt is drawn once. The first
        // terminal in a window has no pane measured yet, and its own view
        // measures it.
        let measured = self
            .terminal()
            .map(|view| view.read(cx).applied_size())
            .filter(|size| size.0 > 0 && size.1 > 0);
        let (columns, rows) = measured.unwrap_or((INITIAL_COLUMNS, INITIAL_ROWS));
        let mut config = TerminalSessionConfig::new(id.clone(), cwd, columns, rows, program);
        config.args = args;
        let owner = self.terminals_state.owner.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { owner.spawn(config) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.navigation.pending.remove(&id);
                match result {
                    Ok(shell) => {
                        let terminal_checkout_id = checkout_id.clone();
                        let started: Result<_, String> = if app.interaction.closing {
                            Ok(None)
                        } else {
                            app.navigation.try_add_session(
                                Session {
                                    id: id.clone(),
                                    checkout_id,
                                    name,
                                    created_at: String::new(),
                                    session_type,
                                    status: SavedSessionStatus::Active,
                                },
                                (app.terminals_state.latest_terminal_request.as_deref()
                                    == Some(&id))
                                .then_some(revision),
                                || {
                                    let terminal = cx.new(|cx| {
                                        TerminalView::in_workspace(
                                            shell.session.clone(),
                                            shell.metrics.clone(),
                                            cx,
                                        )
                                    });
                                    // A background terminal may never get a layout pass.
                                    // Start it at the known pane size when available.
                                    if let Some((columns, rows)) = measured {
                                        shell
                                            .session
                                            .start_at(columns, rows)
                                            .map_err(|error| error.to_string())?;
                                    }
                                    Ok(terminal)
                                },
                            )
                        };
                        if let Ok(Some(terminal)) = started {
                            app.attach_refusals(&terminal, cx);
                            app.attach_links(&terminal, &terminal_checkout_id, window, cx);
                            app.terminals_state.terminals.insert(
                                id.clone(),
                                LiveTerminal {
                                    checkout_id: terminal_checkout_id,
                                    view: terminal,
                                    shell,
                                },
                            );
                            // Only while the terminal is still what is being
                            // asked for. A preview opened while this shell was
                            // spawning is what the person is looking at now, and
                            // a late answer never takes it back.
                            if app.navigation.active_session.as_deref() == Some(&id)
                                && app.document_pane.open_document.is_none()
                                && app.document_pane.document_target.is_none()
                                && app.diff_pane.open_diff.is_none()
                            {
                                app.focus_terminal(window, cx);
                            }
                            app.persist();
                        } else {
                            if let Err(error) = started {
                                app.push_error(error, cx);
                            }
                            let owner = app.terminals_state.owner.clone();
                            cx.background_executor()
                                .spawn(async move {
                                    if let Err(error) = owner.close_one(&id) {
                                        log::warn!("terminal cleanup failed: {error}");
                                    }
                                })
                                .detach();
                        }
                    }
                    Err(error) => app.push_error(error, cx),
                }
                cx.notify();
            });
            // If the entity disappeared, its owner stops every registered shell,
            // including this worker's result; no UI callback is needed for cleanup.
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn focus_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminal() {
            terminal.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.frame.focus_pending = false;
    }

    /// Whether the centre pane is showing the pinned view.
    ///
    /// The pin names what the pane was on, and this asks whether the pane is
    /// still on it: the pane only shows a view of the workdir it is on, so a
    /// pin that belongs to another workdir is never the one on screen.
    pub(crate) fn shows_pinned_view(&self) -> bool {
        let Some(pin) = self.view_pin.as_ref() else {
            return false;
        };
        if self.navigation.active_checkout.as_deref() != Some(pin.checkout_id.as_str()) {
            return false;
        }
        match pin.kind {
            ViewKind::Preview => {
                let document = self
                    .document_pane
                    .document_target
                    .as_ref()
                    .map(|(id, path)| (id, path.as_str()))
                    .or_else(|| {
                        self.document_pane
                            .open_document
                            .as_ref()
                            .map(|(id, preview)| (id, preview.path()))
                    });
                document.is_some_and(|(id, path)| {
                    id == &pin.checkout_id && Some(path) == pin.path.as_deref()
                })
            }
            ViewKind::Diff => self.diff_pane.open_diff.as_ref().is_some_and(|(id, path)| {
                id == &pin.checkout_id && path.as_deref() == pin.path.as_deref()
            }),
        }
    }

    /// Ask the platform for a directory and open it.
    ///
    /// The native picker is the first answer. When it cannot open — on Linux
    /// it is the desktop portal, which a machine may not run — the path is
    /// asked for instead, so that adding a directory is never a button that
    /// does nothing.
    pub(crate) fn choose_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interaction.opening || self.interaction.closing {
            return;
        }
        self.interaction.opening = true;
        let revision = self.navigation.revision;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open directory".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    let path = paths[0].clone();
                    background
                        .spawn(async move { navigation::open_directory(&path).map(Some) })
                        .await
                }
                Ok(Ok(_)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let _ = view.update_in(cx, |app, window, cx| {
                app.interaction.opening = false;
                if !app.interaction.closing {
                    match result {
                        Ok(Some(opened)) => {
                            app.merge_opened_directory(opened, revision, window, cx)
                        }
                        Ok(None) => (),
                        Err(error) => {
                            app.push_error(error, cx);
                            // The picker could not open, so the path is asked
                            // for instead.
                            app.open_directory_fallback(window, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The second answer to "open a directory": the path, typed.
    ///
    /// The native picker is the first answer. On Linux it is the desktop
    /// portal, which is a service the desktop session may not run: without
    /// this, adding a directory would be a button that does nothing at all.
    pub(crate) fn open_directory_fallback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.open_directory.is_some() || self.interaction.closing {
            return;
        }
        let path = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.select_all(window, cx);
            input
        });
        path.read(cx).focus_handle(cx).focus(window, cx);
        self.dialogs.open_directory = Some(OpenDirectoryDraft {
            path,
            error: None,
            busy: false,
        });
        cx.notify();
    }

    /// Open the directory whose path is being typed.
    ///
    /// The read is Git's, so it runs off the UI thread, and the dialog stays
    /// open with what went wrong when it fails.
    pub(crate) fn submit_open_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.dialogs.open_directory.as_ref() else {
            return;
        };
        if draft.busy {
            return;
        }
        let typed = draft.path.read(cx).value().trim().to_owned();
        if typed.is_empty() {
            if let Some(draft) = self.dialogs.open_directory.as_mut() {
                draft.error = Some("Type the path of the directory to open.".into());
            }
            cx.notify();
            return;
        }
        let path = PathBuf::from(typed);
        let revision = self.navigation.revision;
        if let Some(draft) = self.dialogs.open_directory.as_mut() {
            draft.busy = true;
            draft.error = None;
        }
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = background
                .spawn(async move { navigation::open_directory(&path) })
                .await;
            let _ = view.update_in(cx, |app, window, cx| {
                let Some(draft) = app.dialogs.open_directory.as_mut() else {
                    return;
                };
                draft.busy = false;
                match result {
                    Ok(opened) => {
                        app.dialogs.open_directory = None;
                        if !app.interaction.closing {
                            app.merge_opened_directory(opened, revision, window, cx);
                        }
                    }
                    Err(error) => {
                        draft.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Add an opened directory to the workspace, and make it the one on screen.
    ///
    /// The directory is selected only when nothing else changed the workspace
    /// while it was being opened: a selection made by the person since then
    /// is theirs, not this one's.
    fn merge_opened_directory(
        &mut self,
        opened: navigation::OpenedDirectory,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation.archived.contains(&opened.checkout_id) {
            self.push_error(
                "This worktree is archived. Restore it from its repository menu first.",
                cx,
            );
            return;
        }
        let select = self.navigation.revision == revision;
        self.navigation.merge(opened, select);
        self.membership_revision += 1;
        self.persist();
        self.refresh_diff_totals(cx);
        if select {
            self.focus_terminal(window, cx);
        }
    }

    /// The window's background loop: one wake every [`TICK`], and on each wake
    /// whatever the window's current visibility says is due.
    ///
    /// Every Git read this window makes comes from here or from a change the
    /// person made, and each pass carries its own [`GitReadBudget`]. A pass that
    /// runs out of time reports that; it never reports a number it did not
    /// finish counting.
    fn start_maintenance(&mut self, cx: &mut Context<Self>) {
        let background = cx.background_executor().clone();
        self.frame._maintenance = Some(cx.spawn(async move |view, cx| {
            let mut ticks: u64 = 0;
            let mut terminal_rows = HashMap::new();
            loop {
                background.timer(TICK).await;
                ticks += 1;
                let Ok((epoch, roots, closing)) = view.update(cx, |app, cx| {
                    if let Some(error) = app.terminals_state.owner.writer_failure() {
                        app.push_error(error, cx);
                    }
                    let cadence = cadence(app.frame.visible);
                    if app.frame.visible && app.terminals_state.rows_changed(&mut terminal_rows) {
                        cx.notify();
                    }
                    // Counted far less often than membership is refreshed: a
                    // line total is a full Git read of every changed file, and
                    // this is a background refresh, not a Git watcher.
                    if ticks.is_multiple_of(FULL_COUNT_EVERY_TICKS) {
                        app.refresh_diff_totals(cx);
                    } else if ticks.is_multiple_of(cadence.count_every)
                        && !app.files_panel.diff_refresh_running
                    {
                        // A slow sweep must not turn a routine tick into another full sweep.
                        app.count_diff_totals(CountScope::Focused, cx);
                    }
                    if ticks.is_multiple_of(cadence.count_every)
                        && let Some(id) = app.navigation.active_checkout.clone()
                        && (app.navigation.panels_visible || app.diff_pane.open_diff.is_some())
                        && !app.files_panel.git_status_running.contains(&id)
                    {
                        app.request_git_status(&id, cx);
                    }
                    (
                        app.membership_revision,
                        if ticks.is_multiple_of(cadence.discover_every) {
                            app.navigation
                                .repos
                                .iter()
                                // A Git workdir is read on every pass. A plain
                                // one is read once it carries a repository of
                                // its own: that is what an agent does when it
                                // sets one up, and the worktrees it made then
                                // belong to the panel.
                                .filter(|repo| {
                                    repo.kind == RepoKind::Git
                                        || navigation::has_repository_marker(Path::new(&repo.root))
                                })
                                .map(|repo| (repo.id.clone(), repo.root.clone()))
                                .collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        },
                        app.interaction.closing,
                    )
                }) else {
                    return;
                };
                // The window's own read of its terminals, asked beside the pass
                // above rather than inside it: that one is Git, this one is the
                // shells. A window that has not drawn yet has no window to ask
                // in, and the next tick asks again.
                let _ =
                    view.update_in(cx, |app, window, cx| app.close_exited_terminals(window, cx));
                if closing {
                    return;
                }
                // An empty root list is a tick with no discovery due. It is also
                // how a hidden window spends its time: still awake, still
                // counting lines, but not asking Git for anything it has
                // already been told.
                if roots.is_empty() {
                    continue;
                }
                let sweep = GitReadBudget::new(SWEEP_BUDGET);
                let mut results = Vec::with_capacity(roots.len());
                for batch in roots.chunks(SWEEP_CONCURRENCY) {
                    let reads = batch
                        .iter()
                        .cloned()
                        .map(|(id, root)| {
                            let within = GitReadBudget::new(
                                sweep.remaining().unwrap_or_default().min(REPO_BUDGET),
                            );
                            background.spawn(async move {
                                (
                                    id,
                                    navigation::open_directory_with_budget(
                                        Path::new(&root),
                                        within,
                                    ),
                                )
                            })
                        })
                        .collect::<Vec<_>>();
                    for read in reads {
                        results.push(read.await);
                    }
                }
                if view
                    .update(cx, |app, cx| {
                        if app.interaction.closing || app.membership_revision != epoch {
                            return false;
                        }
                        let previous = FilesPanel::diff_checkout_paths(&app.navigation);
                        let mut changed = false;
                        for (id, result) in results {
                            if !app.navigation.repos.iter().any(|repo| repo.id == id) {
                                continue;
                            }
                            match result {
                                Ok(opened) => {
                                    // A folder that has become part of another
                                    // repository is not that repository's
                                    // workdir: it keeps the folder it was.
                                    if opened.repo.id != id {
                                        continue;
                                    }
                                    changed |= app.navigation.merge_repo(opened.repo);
                                }
                                Err(error) => {
                                    if let Some(repo) =
                                        app.navigation.repos.iter_mut().find(|repo| repo.id == id)
                                    {
                                        for checkout in &mut repo.checkouts {
                                            checkout.is_missing =
                                                !Path::new(&checkout.path).is_dir();
                                        }
                                    }
                                    app.push_error(error, cx);
                                }
                            }
                        }
                        if previous != FilesPanel::diff_checkout_paths(&app.navigation) {
                            app.refresh_diff_totals(cx);
                        }
                        // Discovery errors already notify through push_error.
                        if changed && app.frame.visible {
                            cx.notify();
                        }
                        true
                    })
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    /// Count the line changes in every checkout this window can see.
    ///
    /// Each checkout is counted from the repository and the checkout this
    /// window already discovered: `diff_totals_for_checkout` revalidates the
    /// identity it is handed and never rediscovers, so a sweep is one Git read
    /// per checkout instead of a fresh `open_directory` per checkout first.
    ///
    /// Overlapping requests collapse into one more pass rather than a second
    /// sweep, and a pass whose result would describe a membership this window
    /// has since left is dropped by [`Self::apply_diff_totals`].
    pub(crate) fn refresh_diff_totals(&mut self, cx: &mut Context<Self>) {
        self.count_diff_totals(CountScope::All, cx);
    }

    fn count_diff_totals(&mut self, scope: CountScope, cx: &mut Context<Self>) {
        if self.interaction.closing {
            return;
        }
        let diff = self.diff_pane.open_diff.as_ref().map(|(id, _)| id.as_str());
        let work = FilesPanel::diff_checkout_work(&self.navigation, diff, scope);
        self.files_panel
            .prune_checkout_caches(&self.navigation, scope, &work);
        if self.files_panel.diff_refresh_running {
            self.files_panel.diff_refresh_again = true;
            return;
        }
        if work.is_empty() {
            return;
        }
        let revision = self.membership_revision;
        // The figures are counted against the origin the window is asking about,
        // so a sweep that answers for another one is a sweep about another change
        // set and is dropped rather than drawn.
        let origin = self.diff_pane.diff_origin.clone();
        self.files_panel.diff_refresh_running = true;
        let executor = cx.background_executor().clone();
        let worker = executor.clone().spawn({
            let executor = executor.clone();
            let counted = origin.clone();
            async move { count_sweep(work, counted, executor).await }
        });
        cx.spawn(async move |view, cx| {
            let totals = worker.await;
            let _ = view.update(cx, |app, cx| {
                app.files_panel.diff_refresh_running = false;
                app.apply_diff_totals(revision, origin, totals, cx);
                if std::mem::take(&mut app.files_panel.diff_refresh_again)
                    || revision != app.membership_revision
                {
                    app.refresh_diff_totals(cx);
                }
            });
        })
        .detach();
    }

    /// Record one pass's answers.
    ///
    /// A pass counted against another origin is about another change set, so it
    /// is dropped whole: its figures would describe changes this window is not
    /// showing.
    ///
    /// A checkout that could not be counted loses its figure and draws
    /// nothing: an absent figure is "not counted", and a figure of zero is a
    /// claim about the working tree that a timed-out read is not entitled to
    /// make. Whatever was counted before a failure stays counted nowhere for
    /// that checkout until a later pass answers, so a row never shows a stale
    /// number as though it were this pass's.
    fn apply_diff_totals(
        &mut self,
        revision: u64,
        origin: navigation::DiffOrigin,
        totals: Vec<(String, String, Result<DiffTotals, String>)>,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.closing
            || self.membership_revision != revision
            || self.diff_pane.diff_origin != origin
        {
            return;
        }
        let changed = self
            .files_panel
            .update_diff_totals(&self.navigation, totals);
        if changed && self.frame.visible {
            cx.notify();
        }
    }

    pub(crate) fn request_close_terminal(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.closing_sessions.contains(id) || self.interaction.closing {
            return;
        }
        let Some(terminal) = self.terminals_state.terminals.get(id) else {
            return;
        };
        if terminal.needs_close_confirmation() {
            let id = id.to_owned();
            let view = cx.entity().downgrade();
            crate::confirmation::ask(window, cx, "Close this terminal?",
                "A running process may be stopped. If its state is unavailable, closing may still interrupt work.",
                &[("Cancel", ButtonVariant::Default), ("Close terminal", ButtonVariant::Danger)],
                move |choice, window, cx| {
                    if choice == 1 {
                        let _ = view.update(cx, |app, cx| app.close_terminal(&id, window, cx));
                    }
                });
        } else {
            self.close_terminal(id, window, cx);
        }
    }

    /// Close every session whose shell is gone, the way a terminal closes when
    /// the shell in it exits.
    ///
    /// `exit` and `:q` are how a shell is ended on purpose, so the session goes
    /// with it. A session left behind shows a frozen frame that looks like a
    /// hung app, and the only way out would be the close button on a row
    /// somebody has to go looking for. The close asks about the session once
    /// more before acting and finds the process already gone, so the question
    /// that belongs to stopping a live process stays on the close the person
    /// asked for.
    ///
    /// Asked from the window's tick, so a shell that exited while the window was
    /// behind something else is noticed without anybody looking for it.
    fn close_exited_terminals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interaction.closing {
            return;
        }
        let exited = self
            .terminals_state
            .exited_ids(&self.interaction.closing_sessions);
        for id in exited {
            self.request_close_terminal(&id, window, cx);
        }
    }

    fn close_terminal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.interaction.closing_sessions.insert(id.into()) {
            return;
        }
        let owner = self.terminals_state.owner.clone();
        let id = id.to_owned();
        let closing_id = id.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { owner.close_one(&closing_id) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.interaction.closing_sessions.remove(&id);
                match result {
                    Ok(()) => {
                        app.terminals_state.terminals.remove(&id);
                        app.navigation.remove_session(&id);
                        app.persist();
                        app.focus_terminal(window, cx);
                    }
                    Err(error) => app.push_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn request_app_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close(CloseAction::Application, window, cx);
    }

    pub(crate) fn request_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close(CloseAction::Window, window, cx);
    }

    fn request_close(&mut self, action: CloseAction, window: &mut Window, cx: &mut Context<Self>) {
        self.document_pane.refresh_document_draft(cx);
        if self
            .document_pane
            .document_view
            .as_ref()
            .is_some_and(|document| {
                document.is_dirty()
                    || document.saving
                    || document.formatting
                    || document.durability_uncertain
            })
        {
            self.request_document_transition(
                Box::new(move |app, window, cx| {
                    // A clean save may still be on screen if the subsequent
                    // busy-terminal prompt is canceled. Only drop a discard.
                    if app
                        .document_pane
                        .document_view
                        .as_ref()
                        .is_some_and(|doc| doc.is_dirty())
                    {
                        app.clear_document(cx);
                    }
                    app.request_close(action, window, cx);
                }),
                window,
                cx,
            );
            return;
        }
        if self.interaction.closing {
            return;
        }
        let busy =
            self.terminals_state.needs_close_confirmation() || !self.navigation.pending.is_empty();
        // The window's own size is kept as it is left, so the next launch
        // opens the window the way it was left.
        self.frame.save_window_geometry();
        if busy {
            const WINDOW_CLOSE_CHOICES: &[(&str, ButtonVariant)] = &[
                ("Cancel", ButtonVariant::Default),
                ("Stop and close", ButtonVariant::Danger),
            ];
            const APP_QUIT_CHOICES: &[(&str, ButtonVariant)] = &[
                ("Cancel", ButtonVariant::Default),
                ("Stop and quit", ButtonVariant::Danger),
            ];
            let (title, choices) = match action {
                CloseAction::Window => {
                    ("Close Muster and stop its terminals?", WINDOW_CLOSE_CHOICES)
                }
                CloseAction::Application => {
                    ("Quit Muster and stop its terminals?", APP_QUIT_CHOICES)
                }
            };
            let view = cx.entity().downgrade();
            crate::confirmation::ask(
                window,
                cx,
                title,
                "All terminals in this window will be stopped, including terminals in other directories.",
                choices,
                move |choice, window, cx| {
                    if choice == 1 {
                        let _ = view.update(cx, |app, cx| match action {
                            CloseAction::Window => app.finish_window_close(window, cx),
                            CloseAction::Application => cx.quit(),
                        });
                    }
                },
            );
        } else {
            match action {
                CloseAction::Window => self.finish_window_close(window, cx),
                CloseAction::Application => cx.quit(),
            }
        }
    }

    fn finish_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interaction.closing {
            return;
        }
        self.interaction.closing = true;
        self.persist();
        // The pictures this window was showing go with it: the application
        // keeps a decoded picture until it is told otherwise, and a window that
        // is gone is not showing anything.
        self.document_pane.document_assets.release_all(cx);
        let owner = self.terminals_state.owner.clone();
        let worker = cx.background_executor().spawn(async move {
            owner.stop();
        });
        cx.spawn_in(window, async move |view, cx| {
            worker.await;
            let _ = view.update_in(cx, |_, window, _| window.remove_window());
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.navigation.session(id) else {
            return;
        };
        let name = session.name.clone();
        let id = id.to_owned();
        let input = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).validate(|value, _| value.chars().count() <= 60);
            input.set_value(name, window, cx);
            input.select_all(window, cx);
            input
        });
        input.read(cx).focus_handle(cx).focus(window, cx);
        let subscription = cx.subscribe_in(&input, window, |app, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                app.commit_rename(window, cx);
            }
        });
        self.interaction.editing = Some(Rename {
            id,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.interaction.editing.take() else {
            return;
        };
        let name = edit.input.read(cx).value();
        if !name.trim().is_empty()
            && let Err(error) = self.navigation.rename(&edit.id, &name)
        {
            self.push_error(error, cx);
        }
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// Ask Git what a worktree of `repo_id` would be created from.
    ///
    /// The dialog opens first with the branch it suggests, so the answer is a
    /// line inside it rather than a spinner over the whole window. A repository
    /// with no resolvable default branch keeps the dialog open and says so: the
    /// starting point is the one thing that cannot be guessed.
    pub(crate) fn open_worktree_dialog(
        &mut self,
        repo_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.closing
            || self.dialogs.worktree.is_some()
            || self.dialogs.worktree_removal.is_some()
        {
            return;
        }
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == repo_id)
            .cloned()
        else {
            return;
        };
        if repo.kind != RepoKind::Git
            || !repo
                .checkouts
                .iter()
                .any(|item| item.is_primary && !item.is_missing)
        {
            self.push_error("Worktrees need an available primary Git checkout.", cx);
            cx.notify();
            return;
        }
        let mut field = |value: &str, cx: &mut App| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value.to_owned(), window, cx);
                input.select_all(window, cx);
                input
            })
        };
        let task = field("new-task", cx);
        task.update(cx, |input, cx| {
            input.set_validator(|value, _| value.chars().count() <= 120, cx)
        });
        let branch = field("feature/new-task", cx);
        let base = field("", cx);
        let subscriptions = vec![
            cx.subscribe_in(&task, window, |app, _, event, window, cx| match event {
                InputEvent::Change => {
                    app.sync_worktree_branch(window, cx);
                    // The destination follows the task even after a manual branch edit.
                    cx.notify();
                }
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => app.submit_worktree(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&branch, window, |app, _, event, _, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(draft) = app.dialogs.worktree.as_mut()
                {
                    if !draft.syncing_branch {
                        draft.branch_edited = true;
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&branch, window, |app, _, event, window, cx| {
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false
                    }
                ) {
                    app.submit_worktree(window, cx);
                }
            }),
            cx.subscribe_in(&base, window, |app, _, event, window, cx| {
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false
                    }
                ) {
                    app.submit_worktree(window, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        task.read(cx).focus_handle(cx).focus(window, cx);
        let repo_id = repo_id.to_owned();
        let request_id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        self.dialogs.worktree = Some(WorktreeDraft {
            request_id,
            repo_id: repo_id.clone(),
            task,
            branch,
            base,
            // `repo.root` is the canonical primary checkout from discovery.
            // Show its destination immediately, even if Git cannot guess a base branch.
            location: Some(PathBuf::from(&repo.root).join(".worktrees")),
            branch_edited: false,
            syncing_branch: false,
            loading_defaults: true,
            busy: false,
            error: None,
            _subscriptions: subscriptions,
        });
        let worker = cx
            .background_executor()
            .spawn(async move { navigation::worktree_defaults(&repo) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.apply_worktree_defaults(&repo_id, request_id, result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_worktree_defaults(
        &mut self,
        repo_id: &str,
        request_id: u64,
        result: Result<navigation::WorktreeDefaults, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self
            .dialogs
            .worktree
            .as_mut()
            .filter(|draft| draft.repo_id == repo_id && draft.request_id == request_id)
        else {
            return;
        };
        draft.loading_defaults = false;
        match result {
            Ok(defaults) => {
                if draft.base.read(cx).value().trim().is_empty() {
                    let entity = draft.base.clone();
                    entity.update(cx, |input, cx| {
                        input.set_value(defaults.default_branch.clone(), window, cx)
                    });
                }
                draft.location = Some(defaults.location);
                draft.error = None;
            }
            Err(error) => {
                draft.error = Some(format!(
                    "Could not load Git defaults: {error}. Enter an existing branch or ref to continue."
                ));
            }
        }
        cx.notify();
    }

    pub(crate) fn open_worktree_removal_dialog(
        &mut self,
        repo_id: &str,
        checkout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.closing
            || self.dialogs.worktree.is_some()
            || self.dialogs.worktree_removal.is_some()
        {
            return;
        }
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == repo_id)
            .cloned()
        else {
            return;
        };
        let Some(checkout) = repo
            .checkouts
            .iter()
            .find(|item| item.id == checkout_id)
            .cloned()
        else {
            return;
        };
        if repo.kind != RepoKind::Git {
            self.push_error("Only a Git worktree can be archived or deleted here.", cx);
            cx.notify();
            return;
        }
        if checkout.is_primary || self.navigation.home.as_deref() == Some(checkout_id) {
            self.push_error(
                "The primary checkout and Home cannot be archived or deleted.",
                cx,
            );
            cx.notify();
            return;
        }
        if checkout.is_missing {
            self.push_error(
                "This worktree is missing. Hide it to remove it from the panel; its Git metadata and branch are retained.",
                cx,
            );
            cx.notify();
            return;
        }

        let request_id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        self.dialogs.worktree_removal = Some(WorktreeRemovalDraft {
            request_id,
            repo_id: repo.id.clone(),
            checkout_id: checkout.id.clone(),
            info: None,
            loading: true,
            busy: false,
            dirty_confirmed: false,
            unmerged_confirmed: false,
            delete_branch: false,
            error: None,
        });
        let worker = cx
            .background_executor()
            .spawn(async move { navigation::worktree_removal_info(&repo, &checkout) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, _, cx| {
                let Some(draft) = app
                    .dialogs
                    .worktree_removal
                    .as_mut()
                    .filter(|draft| draft.request_id == request_id)
                else {
                    return;
                };
                draft.loading = false;
                match result {
                    Ok(info) => draft.info = Some(info),
                    Err(error) => draft.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether a shell of this window is working in this checkout.
    pub(crate) fn checkout_has_terminal_activity(&self, checkout_id: &str) -> bool {
        self.terminals_state
            .checkout_has_activity(&self.navigation, checkout_id)
    }

    /// Whether a live Pi process is working in this checkout.
    ///
    /// The operating system's own answer, asked of every PTY this window owns.
    /// The sidebar's list of terminals cannot answer it: a terminal may be
    /// closed, or moved to another worktree, while the program it started keeps
    /// running in the directory it was started in. A worktree removed under a
    /// running Pi is a worktree somebody loses work in.
    pub(crate) fn checkout_has_running_pi(&self, checkout_id: &str) -> bool {
        let Some(checkout) = self.navigation.checkout(checkout_id) else {
            return false;
        };
        self.terminals_state
            .checkout_has_running_pi(Path::new(&checkout.canonical_path))
    }

    /// Whether an OpenCode session is working in this checkout, as the service says.
    ///
    /// The service is asked, not the operating system: a session that was started
    /// outside this app has no process of this app's to look at, and where a
    /// foreground program was started is not where an agent is working.
    ///
    /// The read is off the window's thread: a service that takes its time must not
    /// hold the panel while somebody waits for an answer about a worktree.
    fn opencode_activity_read(
        &self,
        checkout_id: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<Option<bool>, String>> {
        let directory = self
            .navigation
            .checkout(checkout_id)
            .map(|checkout| PathBuf::from(&checkout.canonical_path));
        let home = self.agent_watch.service_home.clone();
        cx.background_executor().spawn(async move {
            let home = home.ok_or("The home directory is unavailable.")?;
            let directory = directory.ok_or("The worktree is no longer available.")?;
            crate::agent_watch::read_activity(&home, &directory)
        })
    }

    /// Whether this app has already seen an OpenCode session working in this checkout.
    ///
    /// The record of what the last read said, and what makes an unreadable service a
    /// refusal rather than a stale "idle": a session that was working a moment ago may
    /// still be working now, and nothing has said otherwise.
    pub(crate) fn knows_active_opencode_session(&self, checkout_id: &str) -> bool {
        let Some(checkout) = self.navigation.checkout(checkout_id) else {
            return false;
        };
        self.agent_watch
            .protects_checkout(Path::new(&checkout.canonical_path))
    }

    /// Follow the task name into the branch, until the person takes the branch
    /// over by typing in it. Editing it is not reversible here: a rename would
    /// silently move a branch the person had already chosen.
    fn sync_worktree_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.dialogs.worktree.as_ref() else {
            return;
        };
        if draft.branch_edited || draft.busy {
            return;
        }
        let suggested = format!("feature/{}", Self::slug_for(&draft.task.read(cx).value()));
        let entity = draft.branch.clone();
        if let Some(draft) = self.dialogs.worktree.as_mut() {
            draft.syncing_branch = true;
        }
        entity.update(cx, |input, cx| input.set_value(suggested, window, cx));
        if let Some(draft) = self.dialogs.worktree.as_mut() {
            draft.syncing_branch = false;
        }
    }

    /// Create the worktree on a worker and open a shell in it.
    ///
    /// Git's mutation has no deadline and no rollback: a failure that arrives
    /// after the branch and the directory exist says so and leaves them, because
    /// deleting a branch that now holds someone's commits is worse than a row
    /// the person has to reopen.
    pub(crate) fn submit_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.dialogs.worktree.as_ref() else {
            return;
        };
        if draft.busy || draft.loading_defaults {
            return;
        }
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == draft.repo_id)
            .cloned()
        else {
            return;
        };
        let task = draft.task.read(cx).value().trim().to_owned();
        let branch = draft.branch.read(cx).value().trim().to_owned();
        let typed_base = draft.base.read(cx).value().trim().to_owned();
        let base = typed_base;
        if task.is_empty() || branch.is_empty() || base.is_empty() {
            if let Some(draft) = self.dialogs.worktree.as_mut() {
                draft.error =
                    Some("Enter a task name, a new branch, and the branch it starts from.".into());
                cx.notify();
            }
            return;
        }
        if let Some(draft) = self.dialogs.worktree.as_mut() {
            draft.busy = true;
            draft.error = None;
        }
        let worker = cx
            .background_executor()
            .spawn(async move { navigation::create_worktree(&repo, &task, &branch, &base) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                let mut created = None;
                if let Some(draft) = app.dialogs.worktree.as_mut() {
                    draft.busy = false;
                    match result {
                        Ok(opened) => created = Some(opened),
                        Err(error) => draft.error = Some(error),
                    }
                }
                if let Some(opened) = created {
                    let checkout = opened.checkout_id.clone();
                    app.dialogs.worktree = None;
                    app.membership_revision += 1;
                    app.navigation.merge(opened, true);
                    app.persist();
                    app.refresh_diff_totals(cx);
                    app.request_terminal(&checkout, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The worktree dialog, drawn over the window it belongs to.
    fn can_drag_terminal(&self, id: &str) -> bool {
        let Some(session) = self.navigation.session(id) else {
            return false;
        };
        let source = session.checkout_id.as_str();
        if self.interaction.removing_checkouts.contains(source) {
            return false;
        }
        let reorder = self
            .navigation
            .checkout(source)
            .is_some_and(|checkout| checkout.sessions.iter().any(|session| session.id != id));
        let move_elsewhere = self
            .navigation
            .repos
            .iter()
            .flat_map(|repo| &repo.checkouts)
            .any(|checkout| {
                checkout.id != source
                    && !checkout.is_missing
                    && !self.navigation.archived.contains(&checkout.id)
                    && !self.interaction.removing_checkouts.contains(&checkout.id)
            });
        reorder || move_elsewhere
    }

    pub(crate) fn begin_sidebar_drag(
        &mut self,
        id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.interaction.suppress_sidebar_click = false;
        let Some(source_checkout) = self
            .navigation
            .session(id)
            .map(|session| session.checkout_id.clone())
        else {
            return;
        };
        if self.interaction.closing
            || self.interaction.closing_sessions.contains(id)
            || self
                .interaction
                .editing
                .as_ref()
                .is_some_and(|edit| edit.id == id)
            || !self.can_drag_terminal(id)
        {
            self.interaction.sidebar_drag = None;
            return;
        }
        let point = (position.x.as_f32(), position.y.as_f32());
        self.interaction.sidebar_drag = Some(SidebarDrag {
            kind: SidebarDragKind::Terminal {
                session_id: id.into(),
                source_checkout,
            },
            origin: point,
            position: point,
            started: false,
            target: None,
        });
        cx.notify();
    }

    /// Pick a workdir up, to move it to another place in the panel.
    ///
    /// The home workdir is the one that does not move: it is where the panel
    /// starts, and nothing is put above it.
    pub(crate) fn begin_workdir_drag(
        &mut self,
        id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.interaction.suppress_sidebar_click = false;
        let Some(index) = self.navigation.repos.iter().position(|repo| repo.id == id) else {
            return;
        };
        if self.navigation.home_index() == Some(index) || self.navigation.repos.len() < 2 {
            self.interaction.sidebar_drag = None;
            return;
        }
        let point = (position.x.as_f32(), position.y.as_f32());
        self.interaction.sidebar_drag = Some(SidebarDrag {
            kind: SidebarDragKind::Workdir { repo_id: id.into() },
            origin: point,
            position: point,
            started: false,
            target: None,
        });
        cx.notify();
    }

    /// Move a workdir to another place in the panel.
    ///
    /// The slot is the index the workdir takes in the panel's order after the
    /// move: the number of workdirs that end up above it. The panel's order
    /// is the workspace file's order, so the move is written down and the next
    /// launch draws the workdirs where they were left.
    pub(crate) fn move_workdir(&mut self, id: &str, slot: usize, cx: &mut Context<Self>) {
        if let Err(error) = self.navigation.move_repo(id, slot) {
            self.push_error(error, cx);
        } else {
            self.persist();
        }
        cx.notify();
    }

    pub(crate) fn update_sidebar_drag(
        &mut self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        rows: &Rc<RefCell<Vec<SidebarRowBounds>>>,
        cx: &mut Context<Self>,
    ) {
        if pressed_button != Some(MouseButton::Left) {
            if self.interaction.sidebar_drag.is_some() {
                self.interaction.cancel_sidebar_drag();
                cx.notify();
            }
            return;
        }
        let point = (position.x.as_f32(), position.y.as_f32());
        let Some(drag) = self.interaction.sidebar_drag.as_mut() else {
            return;
        };
        let position_changed = drag.position != point;
        drag.position = point;
        let started_now = !drag.started
            && (point.0 - drag.origin.0).hypot(point.1 - drag.origin.1) >= SIDEBAR_DRAG_THRESHOLD;
        drag.started |= started_now;
        if !drag.started {
            return;
        }
        let target = self
            .interaction
            .sidebar_drop_target_at(&self.navigation, position, rows);
        let drag = self
            .interaction
            .sidebar_drag
            .as_mut()
            .expect("active sidebar drag");
        let changed = drag.target != target;
        drag.target = target;
        if changed || started_now || position_changed {
            cx.notify();
        }
    }

    pub(crate) fn finish_sidebar_drag(
        &mut self,
        position: Point<Pixels>,
        rows: &Rc<RefCell<Vec<SidebarRowBounds>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_sidebar_drag(position, Some(MouseButton::Left), rows, cx);
        let Some(drag) = self.interaction.sidebar_drag.take() else {
            return;
        };
        if drag.started {
            self.interaction.suppress_sidebar_click = true;
            match (&drag.kind, drag.target.as_ref()) {
                (
                    SidebarDragKind::Workdir { repo_id },
                    Some(SidebarDropTarget::Workdir { boundary }),
                ) => {
                    let repo_id = repo_id.clone();
                    let boundary = *boundary;
                    if let Some(slot) = self.navigation.workdir_slot(&repo_id, boundary) {
                        self.move_workdir(&repo_id, slot, cx);
                    }
                }
                (
                    SidebarDragKind::Terminal {
                        session_id,
                        source_checkout,
                    },
                    Some(SidebarDropTarget::Terminal { checkout_id, index }),
                ) => {
                    let source_index =
                        self.navigation
                            .checkout(source_checkout)
                            .and_then(|checkout| {
                                checkout
                                    .sessions
                                    .iter()
                                    .position(|session| session.id == *session_id)
                            });
                    if let Some(source_index) = source_index {
                        let index = *index;
                        if checkout_id != source_checkout || index != source_index {
                            self.move_terminal(session_id, checkout_id, index, window, cx);
                        }
                    }
                }
                _ => {}
            }
        }
        cx.notify();
    }

    pub(crate) fn tick_sidebar_drag(
        &mut self,
        rows: &Rc<RefCell<Vec<SidebarRowBounds>>>,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self
            .interaction
            .sidebar_drag
            .as_ref()
            .filter(|drag| drag.started)
            .map(|drag| drag.position)
        else {
            return;
        };
        let position = gpui_kit::point(px(x), px(y));
        let target = self
            .interaction
            .sidebar_drop_target_at(&self.navigation, position, rows);
        let drag = self
            .interaction
            .sidebar_drag
            .as_mut()
            .expect("active sidebar drag");
        let mut changed = drag.target != target;
        drag.target = target;

        let viewport = self.frame.scroll.bounds();
        if x >= viewport.left().as_f32()
            && x <= viewport.right().as_f32()
            && y >= viewport.top().as_f32()
            && y <= viewport.bottom().as_f32()
        {
            let offset = self.frame.scroll.offset();
            let max = self.frame.scroll.max_offset().y.as_f32();
            let next = if y < viewport.top().as_f32() + SIDEBAR_SCROLL_EDGE {
                (offset.y.as_f32()
                    + sidebar_scroll_step(viewport.top().as_f32() + SIDEBAR_SCROLL_EDGE - y))
                .min(0.0)
            } else if y > viewport.bottom().as_f32() - SIDEBAR_SCROLL_EDGE {
                (offset.y.as_f32()
                    + sidebar_scroll_step(viewport.bottom().as_f32() - SIDEBAR_SCROLL_EDGE - y))
                .max(-max)
            } else {
                offset.y.as_f32()
            };
            if next != offset.y.as_f32() {
                self.frame
                    .scroll
                    .set_offset(gpui_kit::point(offset.x, px(next)));
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn move_terminal(
        &mut self,
        id: &str,
        target: &str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self
            .navigation
            .session(id)
            .map(|session| session.checkout_id.clone());
        if self.interaction.removing_checkouts.contains(target)
            || source
                .as_deref()
                .is_some_and(|source| self.interaction.removing_checkouts.contains(source))
        {
            self.push_error(
                "A worktree being deleted cannot receive or move terminal sessions.",
                cx,
            );
            cx.notify();
            return;
        }
        let cross_checkout = source.as_deref().is_some_and(|source| source != target);
        if let Err(error) = self.navigation.move_session(id, target, index) {
            self.push_error(error, cx);
        } else {
            // A move the person made by hand is not undone by an observation that is
            // older than it.
            let now = muster_core::opencode::now_millis();
            let state = self
                .terminals_state
                .follow_states
                .entry(id.to_string())
                .or_default();
            state.manual_at = Some(now);
            self.terminals_state.follow_revision =
                self.terminals_state.follow_revision.wrapping_add(1);
            if let Some(terminal) = self.terminals_state.terminals.get_mut(id) {
                terminal.checkout_id = target.into();
            }
            if cross_checkout {
                self.push_info(
                    "Terminal moved. Its process and working directory were preserved; no cd was sent.",
                    cx,
                );
                self.focus_terminal(window, cx);
            }
            self.persist();
        }
        cx.notify();
    }

    pub(crate) fn request_dismiss_missing_checkout(
        &mut self,
        checkout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.closing {
            return;
        }
        let Some(checkout) = self.navigation.checkout(checkout_id).filter(|checkout| {
            checkout.is_missing
                && !checkout.is_primary
                && self.navigation.home.as_deref() != Some(checkout_id)
        }) else {
            return;
        };
        let question = format!(
            "Remove missing checkout “{}” from the sidebar?",
            checkout.path
        );
        let id = checkout_id.to_owned();
        let view = cx.entity().downgrade();
        crate::confirmation::ask(
            window, cx, question,
            "This missing checkout will no longer be offered for restoration. No files will be deleted; Git metadata and the branch are kept.",
            &[("Cancel", ButtonVariant::Default), ("Remove checkout", ButtonVariant::Default)],
            move |choice, _, cx| {
                if choice == 1 {
                    let _ = view.update(cx, |app, cx| app.dismiss_missing_checkout(&id, cx));
                }
            },
        );
    }

    fn dismiss_missing_checkout(&mut self, checkout_id: &str, cx: &mut Context<Self>) {
        if self.interaction.closing {
            return;
        }
        if self.checkout_has_terminal_activity(checkout_id) {
            self.push_error(
                "Close this worktree's terminal sessions before hiding it.",
                cx,
            );
        } else {
            match self.navigation.dismiss_missing_checkout(checkout_id) {
                Ok(()) => {
                    self.files_panel.diff_totals.remove(checkout_id);
                    self.membership_revision += 1;
                    self.persist();
                    self.refresh_diff_totals(cx);
                    self.push_info(
                        "Missing checkout removed from the panel. No files were deleted; Git metadata and branch were retained.",
                        cx,
                    );
                }
                Err(error) => self.push_error(error, cx),
            }
        }
        cx.notify();
    }

    /// Reserve before yielding to the network. Every opening/moving path consults
    /// this set; the final check still distrusts facts captured before the yield.
    fn reserve_worktree_removal(
        &mut self,
        id: &str,
        request_id: u64,
        cx: &mut Context<Self>,
    ) -> Option<RemovalCheck> {
        let result = (|| {
            if self.interaction.closing || self.interaction.removing_checkouts.contains(id) {
                return Err("This worktree is already being removed.".into());
            }
            let draft = self
                .dialogs
                .worktree_removal
                .as_ref()
                .filter(|draft| draft.request_id == request_id && draft.checkout_id == id)
                .ok_or("The removal request is no longer current.")?;
            let check = RemovalCheck::authorize(&self.navigation, draft, request_id, id)?;
            Ok(check)
        })();
        match result {
            Ok(check) => {
                self.interaction.removing_checkouts.insert(id.to_string());
                if let Some(draft) = self.dialogs.worktree_removal.as_mut() {
                    draft.busy = true;
                    draft.error = None;
                }
                Some(check)
            }
            Err(error) => {
                self.worktree_removal_error(request_id, error, cx);
                None
            }
        }
    }

    fn revalidate_worktree_removal(&self, check: &RemovalCheck) -> Result<(), String> {
        let id = &check.checkout.id;
        let current = self.dialogs.worktree_removal.as_ref().is_some_and(|draft| {
            draft.request_id == check.request_id && draft.checkout_id == *id && draft.busy
        });
        let repo = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == check.checkout.repo_id);
        if self.interaction.closing
            || !current
            || !self.interaction.removing_checkouts.contains(id)
            || self.navigation.home.as_ref() == Some(id)
            || self.navigation.archived.contains(id)
            || check.checkout.is_primary
            || check.checkout.is_missing
            || self.navigation.checkout(id) != Some(&check.checkout)
            || repo.is_none_or(|repo| repo.kind != RepoKind::Git || repo.root != check.root)
            || RemovalCheck::identities(&check.root, &check.checkout.canonical_path)?
                != check.identities
        {
            return Err(
                "The selected worktree changed while activity was checked. Refresh and retry."
                    .into(),
            );
        }
        if self.checkout_has_terminal_activity(id) {
            return Err("Close this worktree's terminals and wait for pending shell creation before removing it.".into());
        }
        if self.checkout_has_running_pi(id) {
            return Err(
                "Pi is running in this worktree. Close it before removing this worktree.".into(),
            );
        }
        Ok(())
    }

    fn worktree_removal_error(&mut self, request_id: u64, error: String, cx: &mut Context<Self>) {
        if let Some(draft) = self
            .dialogs
            .worktree_removal
            .as_mut()
            .filter(|draft| draft.request_id == request_id)
        {
            self.interaction
                .removing_checkouts
                .remove(&draft.checkout_id);
            draft.error = Some(error);
            draft.busy = false;
        }
        cx.notify();
    }

    pub(crate) fn submit_worktree_archive(&mut self, cx: &mut Context<Self>) {
        let Some((request_id, id, busy)) = self
            .dialogs
            .worktree_removal
            .as_ref()
            .map(|draft| (draft.request_id, draft.checkout_id.clone(), draft.busy))
        else {
            return;
        };
        if busy {
            return;
        }
        if self.checkout_has_terminal_activity(&id) {
            self.worktree_removal_error(
                request_id,
                "Close this worktree's terminal sessions before archiving it.".into(),
                cx,
            );
            return;
        }
        if self.checkout_has_running_pi(&id) {
            self.worktree_removal_error(
                request_id,
                "Pi is running in this worktree. Close it before archiving this worktree.".into(),
                cx,
            );
            return;
        }
        // The service is asked before anything is archived: an OpenCode session that
        // was started outside this app has no terminal of this app's to look at, and
        // archiving a worktree somebody is working in loses their work.
        let Some(check) = self.reserve_worktree_removal(&id, request_id, cx) else {
            return;
        };
        let previously_active = self.knows_active_opencode_session(&id);
        let read = self.opencode_activity_read(&id, cx);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let outcome = read.await;
            let _ = view.update(cx, |app, cx| {
                let previously_active = previously_active || app.knows_active_opencode_session(&id);
                let message = match &outcome {
                    Err(error) => Some(error.clone()),
                    _ => None,
                };
                match crate::agent_watch::activity_verdict(outcome, previously_active) {
                    crate::agent_watch::ActivityVerdict::Busy => app.worktree_removal_error(
                        request_id,
                        "An OpenCode session is working in this worktree. Stop it before archiving this worktree."
                            .into(),
                        cx,
                    ),
                    crate::agent_watch::ActivityVerdict::Unreadable => app.worktree_removal_error(
                        request_id,
                        format!(
                            "{} OpenCode activity could not be verified, so this worktree is not archived.",
                            message.unwrap_or_default()
                        ),
                        cx,
                    ),
                    crate::agent_watch::ActivityVerdict::Clear => {
                        app.archive_worktree(check, cx)
                    }
                }
            });
        })
        .detach();
    }

    /// The worktree is archived, once nothing is working in it.
    fn archive_worktree(&mut self, check: RemovalCheck, cx: &mut Context<Self>) {
        let id = &check.checkout.id;
        let request_id = check.request_id;
        if let Err(error) = self.revalidate_worktree_removal(&check) {
            self.interaction.removing_checkouts.remove(id);
            self.worktree_removal_error(request_id, error, cx);
            return;
        }
        match self.navigation.archive(id) {
            Ok(()) => {
                self.interaction.removing_checkouts.remove(id);
                self.dialogs.worktree_removal = None;
                self.membership_revision += 1;
                self.persist();
                self.refresh_diff_totals(cx);
                cx.notify();
            }
            Err(error) => self.worktree_removal_error(request_id, error, cx),
        }
    }

    pub(crate) fn submit_worktree_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((request_id, repo_id, id, info, confirm_dirty, confirm_unmerged, delete_branch)) =
            self.dialogs.worktree_removal.as_ref().map(|draft| {
                (
                    draft.request_id,
                    draft.repo_id.clone(),
                    draft.checkout_id.clone(),
                    draft.info.clone(),
                    draft.dirty_confirmed,
                    draft.unmerged_confirmed,
                    draft.delete_branch,
                )
            })
        else {
            return;
        };
        if self
            .dialogs
            .worktree_removal
            .as_ref()
            .is_some_and(|draft| draft.busy || draft.loading)
        {
            return;
        }
        let Some(info) = info else {
            self.worktree_removal_error(
                request_id,
                "Git has not returned a removal preview.".into(),
                cx,
            );
            return;
        };
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == repo_id)
            .cloned()
        else {
            self.worktree_removal_error(
                request_id,
                "This repository is no longer open.".into(),
                cx,
            );
            return;
        };
        let Some(checkout) = repo
            .checkouts
            .iter()
            .find(|checkout| checkout.id == id)
            .cloned()
        else {
            self.worktree_removal_error(request_id, "This worktree is no longer open.".into(), cx);
            return;
        };
        if repo.kind != RepoKind::Git
            || checkout.is_primary
            || checkout.is_missing
            || self.navigation.home.as_deref() == Some(&id)
            || info.checkout_id != id
            || info.path != checkout.canonical_path
        {
            self.worktree_removal_error(
                request_id,
                "This is no longer the selected available non-primary worktree. Refresh and retry."
                    .into(),
                cx,
            );
            return;
        }
        if self.checkout_has_terminal_activity(&id) {
            self.worktree_removal_error(
                request_id,
                "Close every terminal session and wait for pending shell creation before deleting this worktree.".into(),
                cx,
            );
            return;
        }
        if self.checkout_has_running_pi(&id) {
            self.worktree_removal_error(
                request_id,
                "Pi is running in this worktree. Close it before deleting this worktree.".into(),
                cx,
            );
            return;
        }
        if !info.dirty_files.is_empty() && !confirm_dirty {
            self.worktree_removal_error(
                request_id,
                "Confirm that uncommitted files may be lost before deleting this worktree.".into(),
                cx,
            );
            return;
        }
        if info.branch.is_none() && info.unmerged_commits > 0 && !confirm_unmerged {
            self.worktree_removal_error(
                request_id,
                "Confirm that detached commits may be lost before deleting this worktree.".into(),
                cx,
            );
            return;
        }
        if delete_branch && info.branch.is_none() {
            self.worktree_removal_error(
                request_id,
                "This worktree has no local branch to delete.".into(),
                cx,
            );
            return;
        }
        let confirmation = muster_core::navigation::WorktreeRemovalConfirmation {
            checkout_id: info.checkout_id.clone(),
            path: info.path.clone(),
            branch: info.branch.clone(),
            head: info.head.clone(),
            dirty_files: info.dirty_files.clone(),
            submodules: info.submodules.clone(),
            default_ref: info.default_ref.clone(),
            unmerged_commits: info.unmerged_commits,
            confirm_dirty,
            confirm_unmerged,
            delete_branch,
        };
        // The service is asked before anything is deleted, for the same reason it is
        // asked before anything is archived.
        let Some(check) = self.reserve_worktree_removal(&id, request_id, cx) else {
            return;
        };
        let previously_active = self.knows_active_opencode_session(&id);
        let read = self.opencode_activity_read(&id, cx);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let outcome = read.await;
            let _ = view.update_in(cx, |app, window, cx| {
                let previously_active = previously_active || app.knows_active_opencode_session(&id);
                let message = match &outcome {
                    Err(error) => Some(error.clone()),
                    _ => None,
                };
                match crate::agent_watch::activity_verdict(outcome, previously_active) {
                    crate::agent_watch::ActivityVerdict::Busy => app.worktree_removal_error(
                        request_id,
                        "An OpenCode session is working in this worktree. Stop it before deleting this worktree."
                            .into(),
                        cx,
                    ),
                    crate::agent_watch::ActivityVerdict::Unreadable => app.worktree_removal_error(
                        request_id,
                        format!(
                            "{} OpenCode activity could not be verified, so this worktree is not deleted.",
                            message.unwrap_or_default()
                        ),
                        cx,
                    ),
                    crate::agent_watch::ActivityVerdict::Clear => app.remove_worktree_now(
                        repo, checkout, confirmation, check, window, cx,
                    ),
                }
            });
        })
        .detach();
    }

    /// The worktree is deleted, once nothing is working in it.
    #[allow(clippy::too_many_arguments)]
    fn remove_worktree_now(
        &mut self,
        repo: muster_core::workspace::Repo,
        checkout: muster_core::workspace::Checkout,
        confirmation: muster_core::navigation::WorktreeRemovalConfirmation,
        check: RemovalCheck,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = check.checkout.id.clone();
        let request_id = check.request_id;
        if let Err(error) = self.revalidate_worktree_removal(&check) {
            self.interaction.removing_checkouts.remove(&id);
            self.worktree_removal_error(request_id, error, cx);
            return;
        }
        let worker = cx
            .background_executor()
            .spawn(async move { navigation::remove_worktree(&repo, &checkout, &confirmation) });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |app, window, cx| {
                match result {
                    Ok(removed) => match app.navigation.forget_removed_worktree(&id) {
                        Ok(()) => {
                            if app
                                .dialogs.worktree_removal
                                .as_ref()
                                .is_some_and(|draft| draft.request_id == request_id)
                            {
                                app.dialogs.worktree_removal = None;
                            }
                            app.files_panel.diff_totals.remove(&id);
                            app.membership_revision += 1;
                            app.persist();
                            app.refresh_diff_totals(cx);
                            app.focus_terminal(window, cx);
                            if let Some(warning) = removed.warning {
                                app.push_info(warning, cx);
                            }
                        }
                        Err(error) => app.worktree_removal_error(
                            request_id,
                            format!("Git removed the worktree, but the sidebar could not update: {error}"),
                            cx,
                        ),
                    },
                    Err(error) => app.worktree_removal_error(request_id, error, cx),
                }
                app.interaction.removing_checkouts.remove(&id);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn restore_archived(
        &mut self,
        repo_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.navigation.repos.iter().find(|repo| repo.id == repo_id) else {
            return;
        };
        let ids = repo
            .checkouts
            .iter()
            .filter(|checkout| {
                !checkout.is_missing && self.navigation.archived.contains(&checkout.id)
            })
            .map(|checkout| checkout.id.clone())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return;
        }
        let message = format!(
            "Restore {} archived {}?",
            ids.len(),
            if ids.len() == 1 {
                "worktree"
            } else {
                "worktrees"
            }
        );
        let view = cx.entity().downgrade();
        crate::confirmation::ask(
            window,
            cx,
            message,
            "Their rows return to the sidebar. Nothing on disk changes.",
            &[
                ("Cancel", ButtonVariant::Default),
                ("Restore", ButtonVariant::Default),
            ],
            move |choice, _, cx| {
                if choice == 1 {
                    let _ = view.update(cx, |app, cx| {
                        for id in ids {
                            if app
                                .navigation
                                .checkout(&id)
                                .is_some_and(|checkout| !checkout.is_missing)
                            {
                                app.navigation.archived.remove(&id);
                            }
                        }
                        app.membership_revision += 1;
                        app.persist();
                        app.refresh_diff_totals(cx);
                        cx.notify();
                    });
                }
            },
        );
    }

    pub(crate) fn remove_repo(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.navigation.repos.iter().find(|repo| repo.id == id) else {
            return;
        };
        if repo
            .checkouts
            .iter()
            .any(|checkout| self.navigation.home.as_deref() == Some(&checkout.id))
        {
            return;
        }
        if repo.checkouts.iter().any(|checkout| {
            self.navigation
                .pending
                .values()
                .any(|pending| pending == &checkout.id)
        }) {
            self.push_error(
                "A worktree is still being created here. Wait for Git to finish before removing the directory.",
                cx,
            );
            cx.notify();
            return;
        }
        // The terminals come with the group. Asking for them to be closed first is
        // a detour that never ends: a launch opens one in the active workdir, and
        // this is that workdir, so the directory the person just opened is the one
        // they can never take back off the panel.
        let terminals = repo
            .checkouts
            .iter()
            .map(|checkout| checkout.sessions.len())
            .sum::<usize>();
        let message = format!("Remove “{}” from the panel?", repo.root);
        let detail = match terminals {
            0 => "No files will be deleted. Opening the directory again brings it back.".to_owned(),
            1 => "No files will be deleted. Its 1 running terminal will be closed. Opening the directory again brings it back.".into(),
            n => format!("No files will be deleted. Its {n} running terminals will be closed. Opening the directory again brings it back."),
        };
        let id = id.to_owned();
        let view = cx.entity().downgrade();
        crate::confirmation::ask(
            window,
            cx,
            message,
            detail,
            if terminals == 0 {
                &[
                    ("Cancel", ButtonVariant::Default),
                    ("Remove from panel", ButtonVariant::Default),
                ]
            } else {
                &[
                    ("Cancel", ButtonVariant::Default),
                    ("Remove from panel", ButtonVariant::Danger),
                ]
            },
            move |choice, window, cx| {
                if choice == 1 {
                    let _ = view.update(cx, |app, cx| {
                    // Revalidate after the prompt: the group can be gone, or a
                    // worktree can be on its way into it, while it was open.
                    let (removed, sessions) = {
                        let Some(repo) = app.navigation.repos.iter().find(|repo| repo.id == id) else {
                            return;
                        };
                        if app.navigation.pending.values().any(|pending| repo.checkouts.iter().any(|checkout| checkout.id == *pending)) {
                            app.push_error(
                                "A worktree is still being created here. Wait for Git to finish before removing the directory.",
                                cx,
                            );
                            return;
                        }
                        (
                            repo.checkouts.iter().map(|checkout| checkout.id.clone()).collect::<Vec<_>>(),
                            repo.checkouts.iter().flat_map(|checkout| checkout.sessions.iter().map(|session| session.id.clone())).collect::<Vec<_>>(),
                        )
                    };
                    for session in &sessions { app.close_terminal(session, window, cx); }
                    app.navigation.repos.retain(|repo| repo.id != id);
                    for checkout in &removed { app.navigation.archived.remove(checkout); }
                    if app.navigation.active_checkout.as_ref().is_some_and(|checkout| removed.contains(checkout)) {
                        app.navigation.active_checkout = None; app.navigation.active_session = None;
                    }
                    app.navigation.revision += 1;
                    app.membership_revision += 1; app.persist(); app.refresh_diff_totals(cx);
                    cx.notify();
                });
                }
            },
        );
    }

    /// Pointer and keyboard entry points must respect the same modal owners.
    pub(crate) fn commands_available(&self, window: &mut Window, cx: &mut App) -> bool {
        !self.interaction.opening
            && !self.interaction.closing
            && self.dialogs.worktree.is_none()
            && self.dialogs.worktree_removal.is_none()
            && self.dialogs.command_palette.is_none()
            && self.interaction.sidebar_drag.is_none()
            && self.interaction.editing.is_none()
            && self.dialogs.settings.is_none()
            && self.dialogs.open_directory.is_none()
            && !self.document_pane.document_grammar_open
            && self.interaction.open_crumb.is_none()
            && self.interaction.open_repo_menu.is_none()
            && self.review.composer.is_none()
            && self.review.delete_confirmation.is_none()
            && !self.review.clear_confirmation
            && !self.review.forget_confirmation
            && self.review.opencode_choice.is_none()
            && !window.has_active_dialog(cx)
            && !window.has_active_sheet(cx)
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.interaction.sidebar_drag.is_some() {
            self.interaction.cancel_sidebar_drag();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let dialog_open =
            self.dialogs.worktree.is_some() || self.dialogs.worktree_removal.is_some();
        if event.keystroke.key == "escape" && (self.interaction.editing.is_some() || dialog_open) {
            if self
                .dialogs
                .worktree
                .as_ref()
                .is_some_and(|draft| draft.busy)
            {
                self.push_error(
                    "This worktree is still being created. Wait for it to finish.",
                    cx,
                );
                cx.notify();
                return;
            }
            if self
                .dialogs
                .worktree_removal
                .as_ref()
                .is_some_and(|draft| draft.busy)
            {
                if let Some(draft) = self.dialogs.worktree_removal.as_mut() {
                    draft.error =
                        Some("Worktree deletion is in progress. Wait for Git to finish.".into());
                }
                cx.notify();
                return;
            }
            self.interaction.editing = None;
            self.dialogs.worktree = None;
            self.dialogs.worktree_removal = None;
            cx.stop_propagation();
            self.focus_terminal(window, cx);
            cx.notify();
            return;
        }
        // After the two Escapes above, because both of them are about something
        // that is in front of the document: a drag in progress and a dialog are
        // the person's Escape, and a draft is only what is left over.
        if self.document_edit_key(&event.keystroke, window, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(shortcut) = shortcut(&event.keystroke) else {
            return;
        };
        if let Shortcut::CommandPalette | Shortcut::Command(_) = shortcut {
            if self.commands_available(window, cx) {
                if let Shortcut::Command(action) = shortcut {
                    if !action.run_shortcut(self, window, cx) {
                        return;
                    }
                } else {
                    crate::command_palette::open(self, window, cx);
                }
                cx.stop_propagation();
            }
            return;
        }
        if shortcut == Shortcut::FocusTerminal {
            let overlay_open = self.interaction.editing.is_some()
                || self.dialogs.worktree.is_some()
                || self.dialogs.worktree_removal.is_some()
                || self.document_pane.document_grammar_open
                || self.dialogs.command_palette.is_some();
            let terminal_focused = self
                .terminal()
                .is_some_and(|terminal| terminal.read(cx).focus_handle(cx).is_focused(window));
            if !overlay_open && !terminal_focused && self.terminal().is_some() {
                self.focus_terminal(window, cx);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.interaction.opening || self.interaction.closing || self.frame.injected {
            return;
        }
        cx.stop_propagation();
        match shortcut {
            Shortcut::Panels => {
                self.toggle_panels(window, cx);
                return;
            }
            Shortcut::Terminal => {
                if let Some(id) = self
                    .navigation
                    .active_checkout
                    .clone()
                    .or_else(|| self.navigation.home.clone())
                {
                    self.request_terminal(&id, window, cx);
                }
            }
            Shortcut::FocusTerminal | Shortcut::CommandPalette | Shortcut::Command(_) => {
                unreachable!("handled before the workspace shortcuts")
            }
        }
        cx.notify();
    }

    /// What a checkout's trailing slot says, or nothing at all.
    ///
    /// `None` both for a checkout nobody counted and for one counted clean,
    /// because the two say different things and the row can only stay silent
    /// about both: a `+0`/`−0` would claim a measurement nobody made, and the
    /// row is where a person looks to learn whether Git was asked at all.
    pub(crate) fn line_slot(counts: Option<&DiffTotals>) -> Option<(u64, u64)> {
        let totals = counts?;
        (totals.additions + totals.deletions > 0).then_some((totals.additions, totals.deletions))
    }

    /// A task name as the directory and branch it suggests.
    ///
    /// Legacy's rule, kept rather than invented: letters, digits, `_`, `.` and
    /// `-` survive, everything else collapses to one `-`, and a name that
    /// reduces to nothing falls back to `new-task` rather than creating a
    /// worktree called `.worktrees/`.
    pub(crate) fn slug_for(value: &str) -> String {
        let mut slug = String::new();
        let mut separator = false;
        for character in value.trim().chars() {
            if character.is_alphanumeric() || matches!(character, '_' | '.' | '-') {
                slug.push(character);
                separator = false;
            } else if !separator {
                slug.push('-');
                separator = true;
            }
        }
        let slug = slug.trim_matches('-').trim_start_matches('.');
        if slug.is_empty() {
            "new-task".into()
        } else {
            slug.to_owned()
        }
    }

    /// The name a session is drawn under: what the live process says it is
    /// doing, or what it was launched as when nothing answers.
    ///
    /// The same name in the crumb and in the sidebar, so the menu of the open
    /// terminal and the row that opened it cannot say two different things
    /// about the same session.
    pub(crate) fn session_label(&self, session: &Session) -> String {
        self.session_presentation(session)
            .map(|(title, _)| title)
            .unwrap_or_else(|| session.name.clone())
    }

    /// Read the program and title from one status sample, without copying
    /// the VT grid or asking the process monitor again for the glyph.
    pub(crate) fn session_presentation(
        &self,
        session: &Session,
    ) -> Option<(String, Option<ForegroundProgram>)> {
        let terminal = &self
            .terminals_state
            .terminals
            .get(&session.id)?
            .shell
            .session;
        let status = terminal.status();
        let app = status.foreground.app.as_deref();
        let program = foreground_program(app);
        let title = (program == Some(ForegroundProgram::OpenCode))
            .then(|| terminal.title())
            .flatten();
        Some((session_title(&session.name, app, title.as_deref()), program))
    }
}

impl Render for TerminalWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let roles = Roles::of(cx);
        if self.frame.focus_pending
            && self.document_pane.open_document.is_none()
            && self.document_pane.document_target.is_none()
            && self.diff_pane.open_diff.is_none()
        {
            self.focus_terminal(window, cx);
        }
        let background = self.frame.material.shell(&roles);
        let text = roles.text;
        // A pane paints its own background; a second tint underneath would
        // all but erase the selected amount of transparency.
        let mut work_surface = gpui_kit::transparent_black();
        let body: AnyElement = if let Some(diff) = self.diff_element(window, cx) {
            diff
        } else if let Some(document) = self.document_element(window, cx) {
            document
        } else if let Some(terminal) = self.terminal() {
            work_surface = self
                .frame
                .material
                .work_surface(roles.surface_base, self.frame.appearance.terminal_opacity);
            terminal.clone().into_any_element()
        } else {
            work_surface = roles.surface_base;
            let available = self
                .navigation
                .active_checkout
                .as_deref()
                .and_then(|id| self.navigation.checkout(id))
                .is_some_and(|checkout| !checkout.is_missing);
            div()
                .id("empty-state")
                .test_support()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(if self.interaction.opening {
                    "Opening workspace…"
                } else if available {
                    "No terminal is open in this directory."
                } else {
                    "Open a directory to get started."
                })
                .child(
                    Button::new("empty-action")
                        .label(if available {
                            "New terminal"
                        } else {
                            "Open directory"
                        })
                        .disabled(self.interaction.opening || self.interaction.closing)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            if available {
                                if let Some(id) = app.navigation.active_checkout.clone() {
                                    app.request_terminal(&id, window, cx);
                                }
                            } else {
                                app.choose_directory(window, cx);
                            }
                        })),
                )
                .into_any_element()
        };
        let body = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(work_surface)
            .child(body)
            .into_any_element();
        let content = if !self.frame.injected && self.navigation.panels_visible {
            let sidebar = self.sidebar(window, cx);
            let inspector = self
                .navigation
                .files_panel_visible
                .then(|| self.files_inspector(window, cx));
            // The panels take the room the title bar leaves, and not the whole
            // window: a group sized to the window is a group that hangs a
            // title bar's height below the window's edge, and a panel whose
            // tree is taller than its own box then holds that height against
            // the group and pushes the sidebar's own footer off the screen.
            match self.navigation.panel_layout {
                // Two panels: the sidebar on the left, the Files panel on the
                // right, and the body between them.
                PanelLayout::Side => div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        h_resizable("workspace-panels")
                            .with_state(&self.frame.resize)
                            .child(
                                resizable_panel()
                                    .flex_none()
                                    .size(px(self.navigation.sidebar_width))
                                    .size_range(px(240.)..px(500.))
                                    .child(sidebar),
                            )
                            .child(resizable_panel().child(body))
                            .when_some(inspector, |group, inspector| {
                                group.child(
                                    resizable_panel()
                                        .flex_none()
                                        .size(px(self.navigation.panel_width))
                                        .size_range(px(200.)..px(480.))
                                        .child(inspector),
                                )
                            })
                            .on_resize(cx.listener(
                                |app, state: &Entity<ResizableState>, _, cx| {
                                    let sizes = state.read(cx).sizes();
                                    if let Some(width) = sizes.first() {
                                        app.navigation.sidebar_width =
                                            width.as_f32().clamp(240., 500.);
                                    }
                                    if let Some(width) = sizes.get(2) {
                                        app.navigation.panel_width =
                                            width.as_f32().clamp(200., 480.);
                                    }
                                    app.persist();
                                    cx.notify();
                                },
                            )),
                    )
                    .into_any_element(),
                // One panel: the sidebar above, the Files panel under it, and
                // the body beside the column they share.
                PanelLayout::Below => {
                    // The column's height is the window's height less the title
                    // bar's, and the split is a share of it.
                    let column = window.viewport_size().height - px(HEADER_HEIGHT);
                    // Reserve the sibling's minimum before the first layout.
                    // The group rescales both bases on resize, so the larger
                    // slot must also be allowed to shrink as the other hits 120.
                    let minimum = px(120.);
                    let top = (column * self.navigation.column_sidebar_share)
                        .clamp(minimum, (column - minimum).max(minimum));
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(
                            h_resizable("workspace-panels-below")
                                .with_state(&self.frame.merged_resize)
                                .child(
                                    resizable_panel()
                                        .flex_none()
                                        .size(px(self.navigation.sidebar_width))
                                        .size_range(px(240.)..px(500.))
                                        .child(match inspector {
                                            None => sidebar,
                                            Some(inspector) => v_resizable("workspace-column")
                                                .with_state(&self.frame.column_resize)
                                                .child(
                                                    resizable_panel()
                                                        .size(top)
                                                        .size_range(minimum..px(2000.))
                                                        .child(sidebar),
                                                )
                                                .child(
                                                    resizable_panel()
                                                        .size((column - top).max(minimum))
                                                        .size_range(minimum..px(2000.))
                                                        .child(inspector),
                                                )
                                                // The split is the sidebar's share of the
                                                // column, so it is what the file keeps:
                                                // a height would not divide the way it
                                                // was drawn in a window of another size.
                                                .on_resize(cx.listener(
                                                    |app, state: &Entity<ResizableState>, _, cx| {
                                                        let sizes = state.read(cx).sizes();
                                                        if let (Some(top), Some(bottom)) =
                                                            (sizes.first(), sizes.get(1))
                                                        {
                                                            let total =
                                                                top.as_f32() + bottom.as_f32();
                                                            if total > 0. {
                                                                app.navigation
                                                                    .column_sidebar_share =
                                                                    (top.as_f32() / total)
                                                                        .clamp(0.1, 0.9);
                                                                app.persist();
                                                            }
                                                        }
                                                    },
                                                ))
                                                .into_any_element(),
                                        }),
                                )
                                .child(resizable_panel().child(body))
                                .on_resize(cx.listener(
                                    |app, state: &Entity<ResizableState>, _, cx| {
                                        let sizes = state.read(cx).sizes();
                                        if let Some(width) = sizes.first() {
                                            app.navigation.sidebar_width =
                                                width.as_f32().clamp(240., 500.);
                                            app.persist();
                                        }
                                        cx.notify();
                                    },
                                )),
                        )
                        .into_any_element()
                }
            }
        } else {
            body
        };
        // The panels' group rescales its slots when the window is resized, and
        // the widths the window goes on to draw at are then not the widths the
        // file keeps: the group's own resize callback answers a drag, and
        // nothing answers a window. The reading is taken after the frame,
        // because the group lays its slots out after the frame is built.
        let viewport = window.viewport_size();
        if viewport != self.frame.viewport {
            self.frame.viewport = viewport;
            let entity = cx.entity();
            window.defer(cx, move |_, cx| {
                entity.update(cx, |app, cx| app.record_panel_widths(cx));
            });
        }
        let dialog = self
            .dialogs
            .worktree
            .as_ref()
            .map(|draft| self.worktree_dialog(draft, cx))
            .or_else(|| {
                self.dialogs
                    .worktree_removal
                    .as_ref()
                    .map(|draft| self.worktree_removal_dialog(draft, cx))
            })
            .or_else(|| self.review_clear_dialog(cx))
            .or_else(|| self.opencode_choice_dialog(cx))
            .or_else(|| self.opencode_forget_dialog(cx))
            .or_else(|| self.review_delete_dialog(cx))
            .or_else(|| {
                self.dialogs
                    .open_directory
                    .as_ref()
                    .map(|draft| self.open_directory_dialog(draft, cx))
            })
            // Last, so a confirmation raised from inside the panel is the dialog on screen
            // rather than the panel behind it.
            .or_else(|| {
                self.dialogs
                    .settings
                    .as_ref()
                    .map(|draft| self.settings_dialog(draft, cx))
            });
        // The frame is the toolkit's own: it draws the border and owns the
        // resize band on the targets that draw their own decorations, and it
        // is a pass-through on the ones that do not.
        div()
            .id("workspace-root")
            .track_focus(&self.frame.workspace_focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(text)
            .capture_key_down(cx.listener(Self::on_key))
            .child(activation_listener())
            .child(self.titlebar(window, cx))
            .child(content)
            .child(self.frame.tooltips.clone())
            .when_some(self.toast_element(cx), |root, toasts| root.child(toasts))
            .when_some(dialog, |root, dialog| root.child(dialog))
    }
}
/// A click that arrives while the window is not active brings the keyboard
/// with it.
///
/// The click is delivered either way -- the toolkit's view answers
/// `acceptsFirstMouse`, so a press on a window that is not key still reaches
/// the element under the pointer -- but nothing in the toolkit asks the
/// platform to make that window the key one. Coming back from another desktop
/// the press therefore lands in this window while the keys keep going to the
/// application that had them, which is what a click is supposed to end.
///
/// The listener is the window's own rather than an element's, and it answers
/// in the capture phase: a child that stops propagation -- the title bar, a
/// link in the terminal -- still leaves the press a click that must activate.
/// It is registered as the root is painted, which is what a window listener
/// asks for, and it does nothing at all once the window is active.
fn activation_listener() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window: &mut Window, _cx: &mut App| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
                if !phase.capture() || window.is_window_active() {
                    return;
                }
                cx.activate(true);
                window.activate_window();
            });
        },
    )
}

impl Drop for TerminalWindow {
    fn drop(&mut self) {
        if !self.frame.injected {
            self.terminals_state.owner.stop();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Panels,
    Terminal,
    FocusTerminal,
    CommandPalette,
    Command(crate::command_palette::PaletteAction),
}
fn shortcut(key: &gpui_kit::Keystroke) -> Option<Shortcut> {
    let expected_modifiers = gpui_kit::Modifiers {
        control: !cfg!(target_os = "macos"),
        shift: true,
        platform: cfg!(target_os = "macos"),
        ..Default::default()
    };
    if key.modifiers == expected_modifiers {
        use crate::command_palette::PaletteAction;
        match key.key.to_ascii_lowercase().as_str() {
            "p" => return Some(Shortcut::CommandPalette),
            "o" => return Some(Shortcut::Command(PaletteAction::OpenDirectory)),
            "g" => return Some(Shortcut::Command(PaletteAction::OpenChanges)),
            "t" => return Some(Shortcut::Command(PaletteAction::NewWorktree)),
            _ => {}
        }
    }
    let app_modifier = if cfg!(target_os = "macos") {
        key.modifiers.platform && !key.modifiers.control
    } else {
        key.modifiers.control && !key.modifiers.platform
    };
    if !app_modifier || key.modifiers.alt {
        return None;
    }
    match key.key.to_lowercase().as_str() {
        "/" | "slash" => Some(Shortcut::Panels),
        "7" if key.modifiers.shift => Some(Shortcut::Panels),
        "n" => Some(Shortcut::Terminal),
        "escape" if key.modifiers.shift => Some(Shortcut::FocusTerminal),
        _ => None,
    }
}
pub(crate) fn toggle(set: &mut std::collections::HashSet<String>, id: &str) {
    if !set.remove(id) {
        set.insert(id.into());
    }
}

struct WorkspaceLoadError {
    message: String,
    can_back_up: bool,
}

impl WorkspaceLoadError {
    fn new(path: &Path, message: String) -> Self {
        Self {
            message,
            can_back_up: muster_core::navigation::workspace_backup_eligible(path),
        }
    }
}

struct RestoredNavigation {
    navigation: Navigation,
    state_path: Option<PathBuf>,
    workspace_error: Option<WorkspaceLoadError>,
    errors: Vec<String>,
}
fn restore_navigation(cwd: &Path) -> RestoredNavigation {
    let mut errors = Vec::new();
    let state_path = navigation::state_path()
        .map_err(|error| errors.push(error))
        .ok();
    let (state, workspace_error) = match state_path.as_deref() {
        Some(path) => match navigation::load(path) {
            Ok(state) => (state, None),
            Err(error) => (
                Default::default(),
                Some(WorkspaceLoadError::new(path, error)),
            ),
        },
        None => (Default::default(), None),
    };
    let mut nav = Navigation::new();
    let active_checkout_id = state.active_checkout_id.clone();
    nav.restore(&state);
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        match Repo::plain(&home, "startup") {
            Ok(mut repo) => {
                repo.name = "Home".into();
                nav.home = Some(repo.checkouts[0].id.clone());
                nav.repos.push(repo);
            }
            Err(error) => errors.push(error),
        }
    }
    restore_roots(&mut nav, &state.roots, &mut errors);
    // Launching a directory selects it by default; a persisted available checkout
    // overrides that fallback after all registered roots have been discovered.
    // The filesystem root is not a workdir: an application opened from the
    // desktop starts in it, so it is not opened and nothing is said about it.
    let launch = if navigation::is_filesystem_root(cwd) {
        None
    } else {
        Some(navigation::open_directory(cwd))
    };
    let mut launched = false;
    match launch {
        Some(Ok(opened)) => {
            nav.merge(opened, true);
            launched = true;
        }
        Some(Err(error)) => errors.push(error),
        None => (),
    }
    if !launched && let Some(home) = nav.home.clone() {
        nav.select_checkout(&home);
    }
    nav.restore_active_checkout(active_checkout_id.as_deref());
    RestoredNavigation {
        navigation: nav,
        state_path,
        workspace_error,
        errors,
    }
}

/// Add the directories the workspace file keeps, in the order it keeps them.
///
/// The filesystem root is not among them: it holds every other directory
/// rather than being one of them, and it is where an application opened from
/// the desktop starts, so an earlier build offered it and kept it in the file.
/// It is left out here, and the next save drops it.
fn restore_roots(nav: &mut Navigation, roots: &[String], errors: &mut Vec<String>) {
    for root in roots {
        if nav.repos.iter().any(|repo| &repo.root == root) {
            continue;
        }
        if navigation::is_filesystem_root(Path::new(root)) {
            continue;
        }
        match navigation::open_directory(Path::new(root)) {
            Ok(opened) => nav.merge(opened, false),
            Err(error) => {
                errors.push(error);
                // Keep a missing registration available for removal instead of
                // silently erasing the saved directory on the next save.
                let id = muster_core::workspace::repo_id_for_path(root);
                let checkout_id = muster_core::workspace::checkout_id_for_path(root);
                nav.repos.push(Repo {
                    id: id.clone(),
                    kind: RepoKind::Plain,
                    name: Path::new(root)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| root.clone()),
                    root: root.clone(),
                    default_branch: None,
                    branches: Vec::new(),
                    created_at: "startup".into(),
                    last_opened_at: "startup".into(),
                    checkouts: vec![muster_core::workspace::Checkout {
                        id: checkout_id,
                        repo_id: id,
                        path: root.clone(),
                        canonical_path: root.clone(),
                        is_primary: true,
                        branch: None,
                        head: None,
                        ahead_of_default: None,
                        changed_files: 0,
                        is_missing: true,
                        sessions: Vec::new(),
                    }],
                });
            }
        }
    }
}

pub fn install_quit_path(cx: &mut App) {
    cx.on_app_quit(|_| {
        let owners = OWNERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .filter_map(|owner| owner.upgrade())
            .collect::<Vec<_>>();
        for owner in owners {
            owner.stop();
        }
        async {}
    })
    .detach();
}

/// The workspace window, so a quit that arrives without a focused element can
/// still be asked of the window that owns the sessions.
///
/// GPUI hands an app-level action handler the application and not a window, so
/// this is how the window is named back to itself: it registers itself here as
/// it is built, and the last one built is the one a quit is asked of.
pub struct WorkspaceWindow(pub WeakEntity<TerminalWindow>);

impl gpui_kit::Global for WorkspaceWindow {}

/// Answer the app menu's Quit wherever the focus happens to be.
///
/// The platform draws a menu item as offered when the action is answerable
/// along the focused element's dispatch path, so an answer attached to one
/// element is offered only while something inside it holds the focus — and a
/// workspace with nothing open has nothing focused at all, which is an app menu
/// whose Quit item is greyed out and a `⌘Q` that does nothing. That is why the
/// answer is registered application-wide, where the platform asks about it.
///
/// The decision is still the window's, because a dirty document has to be
/// preserved, so the question is asked rather than answered here. It is asked
/// once the dispatch has unwound: a window is lent to whoever is updating it,
/// and the window that would answer is lent to the dispatch that carries this.
pub(crate) fn quit_workspace_window(cx: &mut App) {
    let Some(workspace) = cx.try_global::<WorkspaceWindow>().map(|one| one.0.clone()) else {
        return;
    };
    cx.defer(move |cx| {
        let _ = workspace.update_in(cx, |app, window, cx| app.request_app_quit(window, cx));
    });
}
pub fn working_directory() -> PathBuf {
    directory_from(std::env::args_os())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// What a terminal follows when the work it is doing moves to another worktree.
///
/// Read from the preferences file, which is where the panel writes it. A file that
/// cannot be read leaves the follow at its default rather than refusing to start: a
/// preference holds no work, and the default is what the file would have said.
pub(crate) fn follow_setting() -> FollowWorktree {
    muster_core::settings::settings_path()
        .ok()
        .and_then(|path| muster_core::settings::load(&path).ok())
        .map(|settings| settings.terminal.follow_worktree)
        .unwrap_or_default()
}
/// Ignore the executable and recognize only an exact flag before `--`.
/// Directory resolution still takes the first existing directory, including
/// a literal directory named `--dev` after the end-of-options marker.
pub fn launch_profile(args: impl IntoIterator<Item = std::ffi::OsString>) -> Profile {
    if args
        .into_iter()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--dev")
    {
        Profile::Dev
    } else {
        Profile::Standard
    }
}

fn directory_from(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<PathBuf> {
    let mut options = true;
    args.into_iter()
        .skip(1)
        .filter(|arg| {
            if options && arg == "--" {
                options = false;
                return false;
            }
            !options || arg != "--dev"
        })
        .map(PathBuf::from)
        .find(|path| path.is_dir())
}
/// The frame the window asks for.
///
/// `None` is the window manager's own frame, and it is what every platform
/// but Windows asks for.
///
/// On Linux the toolkit's client-side decorations reserve a twenty-pixel band
/// on every side for the shadow they draw, and that band is a margin around
/// the app: the window's own controls sit twenty pixels away from the corner
/// the pointer goes to, the app is framed rather than filling the window, and
/// the band is gone when the window is tiled, so the app looks different
/// maximized than it does not. The controls those decorations draw do not
/// answer the click either, so minimize, maximize and close were three buttons
/// that did nothing.
///
/// Windows keeps the frame the app draws, because server-side decorations
/// would stack a caption and a set of window controls over the bar this window
/// draws for itself.
pub(crate) fn window_frame() -> Option<WindowDecorations> {
    if cfg!(target_os = "windows") {
        Some(WindowDecorations::Client)
    } else {
        None
    }
}

/// The size the window may not go below.
///
/// Narrower than this and the sidebar and a readable terminal cannot both keep
/// a column.
const MIN_WINDOW_WIDTH: f32 = 900.;
const MIN_WINDOW_HEIGHT: f32 = 600.;

/// The window's own size, as its own file keeps it.
///
/// A file that cannot be read leaves the window at its default size: a size is
/// no work, and the file's own refusal is said in the log.
pub fn restored_geometry() -> WindowGeometry {
    let path = match muster_core::window::state_path() {
        Ok(path) => path,
        Err(error) => {
            log::error!("window state path is unavailable: {error}");
            return WindowGeometry::default();
        }
    };
    match muster_core::window::load(&path) {
        Ok(geometry) => geometry,
        Err(error) => {
            log::error!("window state could not be read: {error}");
            WindowGeometry::default()
        }
    }
}

/// The options a window opens with, at the size it is opened at.
///
/// The size is the window's own and the one its own file keeps, and a window
/// that was left maximized comes back maximized: the toolkit asks the platform
/// to zoom the window it has just opened at that size, so un-maximizing it
/// comes back to the size it was left at.
pub fn window_bounds(geometry: WindowGeometry, cx: &App) -> WindowOptions {
    let window_size = size(
        px(geometry.width.max(MIN_WINDOW_WIDTH)),
        px(geometry.height.max(MIN_WINDOW_HEIGHT)),
    );
    let bounds = Bounds::centered(None, window_size, cx);
    WindowOptions {
        window_bounds: Some(if geometry.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
        // The name the platform shows where there is no app-drawn bar to carry
        // it, over the transparent overlay the bar draws into.
        titlebar: Some(TitlebarOptions {
            title: Some(
                match Profile::active() {
                    Profile::Standard => "Muster",
                    Profile::Dev => "Muster Dev",
                }
                .into(),
            ),
            ..TitleBar::title_bar_options()
        }),
        app_id: Some(
            match Profile::active() {
                Profile::Standard => "dev.muster.workspace",
                Profile::Dev => "dev.muster.workspace.dev",
            }
            .into(),
        ),
        // Default to opaque. Only workspace startup with a display observer
        // can request a blurred native surface before opening the window.
        window_background: WindowBackgroundAppearance::Opaque,
        window_decorations: window_frame(),
        // The bar draws and moves the window itself, so AppKit must not also
        // read a title bar there.
        ..TitleBar::window_options()
    }
}

/// The window's own size, and whether it is maximized.
///
/// `current` is what is kept when the platform cannot say: a zoomed macOS
/// window reports the screen's bounds and not the size it was zoomed from, so
/// the size it had before is the one that is kept.
fn window_geometry(window: &Window, current: WindowGeometry) -> WindowGeometry {
    match window.window_bounds() {
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => WindowGeometry {
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            maximized: true,
        },
        WindowBounds::Windowed(bounds) => {
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            // A window that was moved is not a window that was resized, and
            // the platform is not asked about the screen for a move.
            if (width != current.width || height != current.height) && window.is_maximized() {
                // The window is zoomed: its bounds are the screen's, and the
                // size it had before it was zoomed is the one kept.
                return WindowGeometry {
                    maximized: true,
                    ..current
                };
            }
            WindowGeometry {
                width,
                height,
                maximized: false,
            }
        }
    }
}
#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sidebar_tests.rs"]
mod sidebar_tests;

#[cfg(test)]
#[path = "settings_tests.rs"]
mod settings_tests;

#[cfg(test)]
#[path = "titlebar_tests.rs"]
mod titlebar_tests;

#[cfg(test)]
#[path = "tooltip_tests.rs"]
mod tooltip_tests;
