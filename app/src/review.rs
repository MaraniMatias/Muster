//! The window's line-anchored review drafts and their Markdown export.

pub(crate) mod range;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use self::range::{Edge, Source, Span, CHANGED};
use crate::app::TerminalWindow;
use crate::theme::Roles;
use crate::tooltip::RestingTooltip;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{Dialog, DialogContent, DialogFooter};
use gpui_kit::component::diff::{DiffLineRange, DiffSide};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{
    div, px, AnyElement, AppContext, ClipboardItem, Context, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, StatefulInteractiveElement, Styled, TestSupportExt, Window,
};
use muster_core::navigation::DiffOrigin;
use muster_core::review::{
    self, review_anchor_hash, ReviewContext, ReviewNote, ReviewSide, ReviewStorage,
    MAX_NOTE_CODE_BYTES, MAX_NOTE_CONTENT_BYTES, MAX_REVIEW_NOTES,
};
use muster_core::workspace::Checkout;

static NEXT_NOTE_ID: AtomicU64 = AtomicU64::new(0);

type AnchorHashes = HashMap<Span, Option<String>>;

pub(crate) fn note_span(note: &ReviewNote) -> Span {
    Span {
        side: note.side,
        start: note.line_start,
        end: note.line_end.unwrap_or(note.line_start),
    }
}
type AnchorHashCache = HashMap<(String, String), (String, AnchorHashes)>;

/// Review decoration coordinates, independent of the reader's own selection.
fn review_note_range(
    path: &str,
    side: ReviewSide,
    line_start: usize,
    line_end: usize,
) -> DiffLineRange {
    DiffLineRange::new(
        path.to_owned(),
        match side {
            ReviewSide::Old => DiffSide::Original,
            ReviewSide::New => DiffSide::Modified,
        },
        line_start,
        line_end,
    )
}

pub(crate) fn cached_anchor_hashes(
    state: &mut ReviewState,
    checkout_id: &str,
    path: &str,
    revision: &str,
    patch: &str,
    notes: &[ReviewNote],
) -> AnchorHashes {
    let key = (checkout_id.to_owned(), path.to_owned());
    if let Some((cached_revision, hashes)) = state.anchor_hashes.get(&key)
        && cached_revision == revision
    {
        return hashes.clone();
    }
    let lines = review::read_diff_lines(patch);
    let hashes: AnchorHashes = notes
        .iter()
        .filter(|note| note.path == path)
        .map(|note| {
            let span = note_span(note);
            let hash = review::review_range_code(&lines, span.side, span.start, span.end)
                .map(|code| review_anchor_hash(&code));
            (span, hash)
        })
        .collect();
    state
        .anchor_hashes
        .insert(key, (revision.to_owned(), hashes.clone()));
    hashes
}

#[derive(Default)]
pub(crate) struct ReviewState {
    pub(crate) notes: HashMap<String, Vec<ReviewNote>>,

    pub(crate) anchor_hashes: AnchorHashCache,
    pub(crate) composer: Option<ReviewComposer>,
    /// The note whose lines are washed on the diff.
    ///
    /// The mark belongs to a note rather than to a draft: a note that has been
    /// applied says which lines it is about, and that stays on the diff until
    /// another note takes the mark over or that note is deleted. A draft borrows
    /// it while it is being written.
    pub(crate) marked: Option<String>,
    pub(crate) include_outdated: bool,
    /// The note a person asked to delete, with the checkout it belongs to, until
    /// they say whether they meant to.
    pub(crate) delete_confirmation: Option<(String, String)>,
    pub(crate) clear_confirmation: bool,
    pub(crate) clearing: bool,

    pub(crate) exporting: bool,
    /// Where the notes were last saved, so the toolbar can keep naming the file
    /// instead of a toast saying it once and losing it.
    pub(crate) exported: Option<ExportedReview>,
}

/// The file a save wrote, with the checkout and note paths that went into it.
///
/// The checkout is part of it because the file outlives the diff: a review saved
/// for one checkout is still on disk after another checkout's change set is opened,
/// and only the first of the two is what that file holds.
pub(crate) struct ExportedReview {
    pub(crate) checkout_id: String,
    pub(crate) path: PathBuf,
    pub(crate) note_paths: HashSet<String>,
}

impl ReviewState {
    pub(crate) fn draft_in(&self, checkout: &str) -> Option<&ReviewComposer> {
        self.composer
            .as_ref()
            .filter(|draft| draft.checkout_id == checkout)
    }

    pub(crate) fn output_busy(&self) -> bool {
        self.exporting
    }

    /// Finish only the snapshots that actually left the window, not edits made
    /// while the copy or export was in flight. Returns whether their mark went too.
    fn complete_notes(&mut self, checkout: &str, completed: &HashSet<String>) -> bool {
        if completed.is_empty() {
            return false;
        }

        let mut removed = HashSet::new();
        if let Some(notes) = self.notes.get_mut(checkout) {
            notes.retain(|note| {
                if !completed.contains(&review::review_note_key(note)) {
                    return true;
                }
                removed.insert(note.id.clone());
                self.anchor_hashes
                    .remove(&(checkout.to_owned(), note.path.clone()));
                false
            });
        }
        // An editor opened before delivery still holds somebody's writing. Its
        // next Save creates a new pending note rather than editing a removed one.
        if let Some(composer) = self.composer.as_mut().filter(|composer| {
            composer.checkout_id == checkout
                && composer
                    .editing_id
                    .as_ref()
                    .is_some_and(|id| removed.contains(id))
        }) {
            composer.editing_id = None;
            // Retire the ID, not the right to save prose about a missing
            // excerpt. Do not allow a new range to inherit this exception.
            composer.detached_anchor = Some(composer.span());
        }
        let clear_mark = self.marked.as_ref().is_some_and(|id| removed.contains(id));
        if clear_mark {
            self.marked = None;
        }
        clear_mark
    }

    /// Counts and Markdown output use the same saved versions, never draft text.
    pub(crate) fn included_notes(&self, checkout: &str) -> impl Iterator<Item = &ReviewNote> {
        self.notes
            .get(checkout)
            .into_iter()
            .flatten()
            .filter(|note| self.include_outdated || !note.outdated)
    }

    pub(crate) fn notes_for(&self, checkout: &str, path: Option<&str>) -> usize {
        self.included_notes(checkout)
            .filter(|note| path.is_none_or(|path| note.path == path))
            .count()
    }

    /// The paths in `checkout` that hold a note, with how many of them count,
    /// ordered by the first included note on each path.
    ///
    /// The panel's rows are this and nothing else, so the list cannot claim a
    /// file it has no note on, and cannot forget one it does.
    pub(crate) fn noted_paths(&self, checkout: &str) -> Vec<(&str, usize)> {
        let mut paths: Vec<(&str, usize)> = Vec::new();
        // Index by borrowed path while preserving first occurrence order.
        // A scan of all earlier paths for each note is quadratic on a
        // large review, and this runs on every sidebar repaint.
        let mut positions = HashMap::new();
        for note in self.included_notes(checkout) {
            let path = note.path.as_str();
            let index = *positions.entry(path).or_insert_with(|| {
                paths.push((path, 0));
                paths.len() - 1
            });
            paths[index].1 += 1;
        }
        paths
    }
}

pub(crate) struct ReviewComposer {
    pub(crate) checkout_id: String,
    pub(crate) path: String,
    /// Keep the card stationary while the draft changes underneath it.
    pub(crate) anchor: (ReviewSide, usize),
    pub(crate) source: Option<Rc<Source>>,
    pub(crate) side: ReviewSide,
    pub(crate) line_start: usize,
    pub(crate) suggestion: bool,
    seeded: bool,
    detached_anchor: Option<Span>,
    pub(crate) line_end: usize,
    pub(crate) code: String,
    pub(crate) editing_id: Option<String>,
    pub(crate) collapsed: bool,
    pub(crate) input: Entity<TextareaState>,
    _save_keys: gpui_kit::Subscription,
    _subscription: gpui_kit::Subscription,
}

impl ReviewComposer {
    pub(crate) fn span(&self) -> Span {
        Span {
            side: self.side,
            start: self.line_start,
            end: self.line_end,
        }
    }

    pub(crate) fn current(&self, app: &TerminalWindow) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.current(app) && source.matches(self.span(), &self.code))
    }

    pub(crate) fn in_open_diff(&self, app: &TerminalWindow) -> bool {
        app.navigation.active_checkout.as_ref() == Some(&self.checkout_id)
            && app
                .diff_pane
                .open_diff
                .as_ref()
                .is_some_and(|(checkout, path)| {
                    checkout == &self.checkout_id && path.as_ref().is_none_or(|p| p == &self.path)
                })
    }

    fn original_at_anchor<'a>(&self, review: &'a ReviewState) -> Option<&'a ReviewNote> {
        let id = self.editing_id.as_ref()?;
        review.notes.get(&self.checkout_id)?.iter().find(|note| {
            &note.id == id
                && note.path == self.path
                && note.side == self.side
                && note.line_start == self.line_start
                && note.line_end.unwrap_or(note.line_start) == self.line_end
                && note.code == self.code
        })
    }

    // Moving just an endpoint or clearing a saved note is still unsaved work.
    pub(crate) fn has_changes(&self, review: &ReviewState, cx: &gpui_kit::App) -> bool {
        let text = self.input.read(cx).value();
        if self.editing_id.is_none() {
            return !text.is_empty();
        }
        self.original_at_anchor(review).is_none_or(|note| {
            note.content.as_str() != text.as_str()
                || note.content.is_suggestion() != self.suggestion
        })
    }

    pub(crate) fn replacement_unchanged(&self, cx: &gpui_kit::App) -> bool {
        self.suggestion && self.input.read(cx).value().as_str() == self.code
    }

    // Input notifications can also follow a programmatic seed update.
    // Once the text differs, only an explicit Suggest code can seed again.
    fn still_seeded(&mut self, cx: &gpui_kit::App) -> bool {
        self.seeded = self.seeded && self.replacement_unchanged(cx);
        self.seeded
    }

    // Missing anchors allow prose only, including a still-open edit whose
    // previous snapshot was completed while the editor was open.
    pub(crate) fn can_save(&self, app: &TerminalWindow) -> bool {
        !self.collapsed
            && self.in_open_diff(app)
            && (self.current(app)
                || (!self.suggestion
                    && (self.original_at_anchor(&app.review).is_some()
                        || self.detached_anchor == Some(self.span()))))
    }
}

/// The keystroke that finishes a note, registered for as long as the composer is open.
///
/// An interceptor rather than a key handler on the card because it runs before the
/// input's own Return: stopping the platform-modifier+Enter here is what keeps it
/// from also inserting a newline. Enter on its own still writes the newline.
fn review_save_keys(
    input: &Entity<TextareaState>,
    cx: &mut Context<TerminalWindow>,
) -> gpui_kit::Subscription {
    let focus = input.read(cx).focus_handle(cx);
    let weak = cx.weak_entity();
    cx.intercept_keystrokes(move |event, window, cx| {
        if !focus.is_focused(window) {
            return;
        }
        let mods = event.keystroke.modifiers;
        if mods.control
            && mods.alt
            && !mods.platform
            && matches!(event.keystroke.key.as_str(), "up" | "down")
        {
            let edge = if mods.shift { Edge::End } else { Edge::Start };
            let delta = if event.keystroke.key == "up" { -1 } else { 1 };
            let _ = weak.update(cx, |app, cx| app.step_review_edge(edge, delta, window, cx));
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key != "enter" {
            return;
        }
        let app_modifier = if cfg!(target_os = "macos") {
            event.keystroke.modifiers.platform
        } else {
            event.keystroke.modifiers.control
        };
        if !app_modifier || event.keystroke.modifiers.shift {
            return;
        }
        let _ = weak.update(cx, |app, cx| app.save_review_note(cx));
        cx.stop_propagation();
    })
}

enum ReviewOutput {
    Clipboard,
    File,
}

enum PreparedReview {
    Copy(String),
    File(
        HashSet<String>,
        Result<muster_core::files::ReviewExportReceipt, String>,
    ),
}

/// Keep the original snapshot order. Only the exact versions checked by
/// this worker may be marked outdated when control returns to the window.
fn revalidate_review(
    repo: &muster_core::workspace::Repo,
    checkout: &Checkout,
    origin: &DiffOrigin,
    notes: &mut [ReviewNote],
) -> Result<HashSet<String>, String> {
    let mut groups = std::collections::BTreeMap::<&str, Vec<usize>>::new();
    for (index, note) in notes.iter().enumerate() {
        if !note.outdated {
            groups.entry(&note.path).or_default().push(index);
        }
    }
    let mut stale = Vec::new();
    if !groups.is_empty() {
        muster_core::navigation::visit_review_patches(
            repo,
            checkout,
            origin,
            groups.keys().copied(),
            |path, patch| {
                let lines = patch.map(review::read_diff_lines);
                for &index in &groups[path] {
                    let note = &notes[index];
                    let span = note_span(note);
                    let code = lines.as_ref().and_then(|lines| {
                        review::review_range_code(lines, span.side, span.start, span.end)
                    });
                    if code.as_deref() != Some(note.code.as_str()) {
                        stale.push(index);
                    }
                }
            },
        )?;
    }
    Ok(stale
        .into_iter()
        .map(|index| {
            notes[index].outdated = true;
            review::review_note_key(&notes[index])
        })
        .collect())
}

fn review_markdown(notes: &[ReviewNote], range: &str, date: &str) -> String {
    review::build_review_markdown(
        notes,
        &ReviewContext {
            range,
            date,
            language: crate::document::syntax_language,
        },
    )
}

impl TerminalWindow {
    /// The change set a review of this origin is about, as the export names it.
    ///
    /// A branch range names two commits and a change set names one thing: a file that
    /// named a range about the files on disk would be naming another change set.
    pub(crate) fn review_range(&self, checkout: &Checkout, origin: &DiffOrigin) -> String {
        let branch = checkout.branch.as_deref();
        match origin {
            DiffOrigin::DefaultBranch => {
                let base = self.default_branch_name(&checkout.id);
                match branch {
                    Some(branch) => format!("{base}..{branch}"),
                    None => base,
                }
            }
            DiffOrigin::Branch(name) => match branch {
                Some(branch) => format!("{name}..{branch}"),
                None => name.clone(),
            },
            DiffOrigin::WorkingTree => review::ON_DISK.to_owned(),
            DiffOrigin::Staged => review::STAGED.to_owned(),
        }
    }

    fn complete_review_notes(
        &mut self,
        checkout: &str,
        completed: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        if self.review.complete_notes(checkout, completed) {
            cx.notify();
        }
    }

    /// Start a replacement only from an empty comment. Keep the original
    /// excerpt separate for drift detection and the review's source block.
    pub(crate) fn suggest_review_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.review.composer.as_ref().is_some_and(|draft| {
            !draft.collapsed
                && !draft.suggestion
                && draft.current(self)
                && draft.input.read(cx).value().is_empty()
        }) {
            return;
        }
        let draft = self.review.composer.as_mut().expect("open composer");
        draft.suggestion = true;
        draft.seeded = true;
        draft.input.update(cx, |input, cx| {
            input.set_placeholder("Enter replacement code", window, cx);
            input.set_value(draft.code.clone(), window, cx);
        });
        draft.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn observe_review_input(
        &self,
        input: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Subscription {
        cx.observe(input, |app, input, cx| {
            if let Some(draft) = app
                .review
                .composer
                .as_mut()
                .filter(|draft| draft.input == input && draft.seeded)
            {
                draft.still_seeded(cx);
            }
            cx.notify();
        })
    }

    pub(crate) fn comment_instead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self
            .review
            .composer
            .as_mut()
            .filter(|draft| draft.suggestion && !draft.collapsed)
        else {
            return;
        };
        let clear_seed = draft.still_seeded(cx);
        draft.suggestion = false;
        draft.seeded = false;
        draft.input.update(cx, |input, cx| {
            input.set_placeholder("What should change here?", window, cx);
            if clear_seed {
                input.set_value("", window, cx);
            }
        });
        draft.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn begin_review_note(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if range.side() != range.end_side() {
            self.push_info(range::OTHER_SIDE, cx);
            return;
        }
        let span = Span {
            side: match range.side() {
                DiffSide::Original => ReviewSide::Old,
                DiffSide::Modified => ReviewSide::New,
            },
            start: range.start().min(range.end()),
            end: range.start().max(range.end()),
        };
        if let Some(draft) = self.review.composer.as_ref() {
            if draft.collapsed {
                self.push_info(
                    "Resume the draft before adjusting its range or starting another note.",
                    cx,
                );
                return;
            }
            // Use the same edge as the pointer lane, retaining the input and caret.
            if draft.path == range.path().as_str()
                && span.start == span.end
                && let Some(source) = draft.source.as_ref().filter(|_| draft.current(self))
            {
                let target = gpui_kit::component::diff::DiffLinePosition::new(
                    range.path().clone(),
                    range.side(),
                    span.start,
                );
                let next = source
                    .locate(&target)
                    .and_then(|i| source.click(draft.span(), i));
                self.adjust_review_range(next, window, cx);
            } else {
                self.push_info(
                    "Save or cancel the open draft before starting another note.",
                    cx,
                );
            }
            return;
        }
        if let Some(source) = Source::load(self, range.path().as_str()) {
            self.open_comment(Rc::new(source), span, window, cx);
        }
    }

    pub(crate) fn open_comment(
        &mut self,
        source: Rc<Source>,
        span: Span,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.composer.is_some()
            || self
                .interaction
                .removing_checkouts
                .contains(&source.checkout)
            || !source.current(self)
        {
            return;
        }
        let code = match source.code(span) {
            Ok(code) => code,
            Err(reason) => {
                self.push_info(reason, cx);
                return;
            }
        };
        let Span { side, start, end } = span;
        self.navigation
            .keep_view(&source.checkout, crate::app::ViewKind::Diff, &source.path);
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx).auto_grow(3, 6);
            input.set_placeholder("What should change here?", window, cx);
            input
        });
        input.read(cx).focus_handle(cx).focus(window, cx);
        let save_keys = review_save_keys(&input, cx);
        let subscription = self.observe_review_input(&input, cx);
        self.review.composer = Some(ReviewComposer {
            checkout_id: source.checkout.clone(),
            path: source.path.clone(),
            source: Some(source),
            anchor: (side, end),
            side,
            line_start: start,
            line_end: end,
            code,
            editing_id: None,
            suggestion: false,
            seeded: false,
            detached_anchor: None,
            collapsed: false,
            input,
            _save_keys: save_keys,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(crate) fn edit_review_note(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = &self.review.composer {
            if draft.editing_id.as_deref() == Some(id) {
                self.resume_review_note(window, cx);
            } else {
                self.push_info(
                    "Save or cancel the open draft before editing another note.",
                    cx,
                );
            }
            return;
        }
        let Some((checkout, _)) = &self.diff_pane.open_diff else {
            return;
        };
        let Some(note) = self
            .review
            .notes
            .get(checkout)
            .into_iter()
            .flatten()
            .find(|note| note.id == id)
            .cloned()
        else {
            return;
        };
        if self.interaction.removing_checkouts.contains(checkout) {
            return;
        }
        self.navigation
            .keep_view(&note.checkout_id, crate::app::ViewKind::Diff, &note.path);
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx).auto_grow(3, 6);
            input.set_placeholder(
                if note.content.is_suggestion() {
                    "Enter replacement code"
                } else {
                    "What should change here?"
                },
                window,
                cx,
            );
            input.set_value(note.content.as_str().to_owned(), window, cx);
            input
        });
        input.read(cx).focus_handle(cx).focus(window, cx);
        let line_end = note.line_end.unwrap_or(note.line_start);
        let source = Source::load(self, &note.path).map(Rc::new);
        let save_keys = review_save_keys(&input, cx);
        let subscription = self.observe_review_input(&input, cx);
        self.review.composer = Some(ReviewComposer {
            checkout_id: note.checkout_id,
            path: note.path,
            anchor: (note.side, line_end),
            side: note.side,
            line_start: note.line_start,
            line_end,
            code: note.code,
            editing_id: Some(note.id),
            suggestion: note.content.is_suggestion(),
            seeded: false,
            detached_anchor: None,
            collapsed: false,
            input,
            source,
            _save_keys: save_keys,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// The draft temporarily borrows the saved note's mark. Neither mark
    /// enters DiffState's selection, including during a live preview.
    pub(crate) fn review_selection_range(&self) -> Option<DiffLineRange> {
        let (checkout, _) = self.diff_pane.open_diff.as_ref()?;
        if let Some(composer) = self.review.composer.as_ref() {
            return composer
                .current(self)
                .then(|| composer.span().range(&composer.path));
        }
        let id = self.review.marked.as_ref()?;
        let note = self
            .review
            .notes
            .get(checkout)?
            .iter()
            .find(|note| &note.id == id)?;
        Some(review_note_range(
            &note.path,
            note.side,
            note.line_start,
            note.line_end.unwrap_or(note.line_start),
        ))
    }

    pub(crate) fn step_review_edge(
        &mut self,
        edge: Edge,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.review.composer.as_ref() else {
            return;
        };
        let next = draft
            .source
            .as_ref()
            .ok_or(CHANGED)
            .and_then(|source| source.step(draft.span(), edge, delta));
        self.adjust_review_range(next, window, cx);
    }

    pub(crate) fn adjust_review_range(
        &mut self,
        next: Result<Span, &'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.review.composer.as_ref() else {
            return;
        };
        let result = next.and_then(|span| {
            let source = draft
                .source
                .as_ref()
                .filter(|_| draft.current(self))
                .ok_or(CHANGED)?;
            Ok((span, source.code(span)?))
        });
        match result {
            Ok((span, code)) => {
                let draft = self.review.composer.as_mut().expect("draft was checked");
                if draft.still_seeded(cx) {
                    draft
                        .input
                        .update(cx, |input, cx| input.set_value(code.clone(), window, cx));
                }
                draft.side = span.side;
                draft.line_start = span.start;
                draft.line_end = span.end;
                draft.code = code;
                cx.notify();
            }
            Err(reason) => self.push_info(reason, cx),
        }
    }

    pub(crate) fn save_review_note(&mut self, cx: &mut Context<Self>) {
        let Some(composer) = self.review.composer.as_ref() else {
            return;
        };
        let content = composer.input.read(cx).value().to_string();
        if content.trim().is_empty() {
            return;
        }
        if content.len() > MAX_NOTE_CONTENT_BYTES {
            self.push_error("A review note cannot be longer than 8 KiB.", cx);
            return;
        }
        if composer.replacement_unchanged(cx) {
            self.push_info("Edit the proposed code before saving a suggestion.", cx);
            return;
        }
        let content = if composer.suggestion {
            review::ReviewContent::Suggestion {
                replacement: content,
            }
        } else {
            review::ReviewContent::Comment(content)
        };
        if composer.code.len() > MAX_NOTE_CODE_BYTES {
            self.push_error("A review note cannot anchor more than 8 KiB of code.", cx);
            return;
        }
        if !composer.can_save(self) {
            self.push_info(CHANGED, cx);
            return;
        }
        let stale = !composer.current(self);
        let composer = self.review.composer.take().expect("composer was checked");
        let mut applied = composer.editing_id.clone();
        self.review
            .anchor_hashes
            .remove(&(composer.checkout_id.clone(), composer.path.clone()));
        let notes = self
            .review
            .notes
            .entry(composer.checkout_id.clone())
            .or_default();
        if let Some(id) = composer.editing_id {
            if let Some(note) = notes.iter_mut().find(|note| note.id == id) {
                let line_end =
                    (composer.line_end != composer.line_start).then_some(composer.line_end);
                let reanchored = note.side != composer.side
                    || note.line_start != composer.line_start
                    || note.line_end != line_end
                    || note.code != composer.code;
                note.content = content;
                if reanchored {
                    note.side = composer.side;
                    note.line_start = composer.line_start;
                    note.line_end = line_end;
                    note.code_hash = review_anchor_hash(&composer.code);
                    note.code = composer.code;
                    note.outdated = false;
                }
            }
        } else {
            if notes.len() >= MAX_REVIEW_NOTES {
                self.review.composer = Some(composer);
                self.push_error("A checkout cannot hold more than 1000 review notes.", cx);
                return;
            }
            let serial = NEXT_NOTE_ID.fetch_add(1, Ordering::Relaxed);
            let epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let id = format!("note-{}-{epoch}-{serial}", std::process::id());
            notes.push(ReviewNote {
                id: id.clone(),
                checkout_id: composer.checkout_id,
                path: composer.path,
                side: composer.side,
                line_start: composer.line_start,
                line_end: (composer.line_end != composer.line_start).then_some(composer.line_end),
                content,
                code_hash: review_anchor_hash(&composer.code),
                code: composer.code,
                outdated: stale,
            });
            applied = Some(id);
        }
        // The note that was applied owns the mark: its lines stay washed on the
        // diff until another note takes the mark over or that note is deleted.
        self.review.marked = applied;
        cx.notify();
    }

    pub(crate) fn collapse_review_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.review.composer.as_ref() else {
            return;
        };
        if draft.has_changes(&self.review, cx) {
            self.review
                .composer
                .as_mut()
                .expect("draft was checked")
                .collapsed = true;
        } else {
            self.review.composer = None;
        }
        if let Some(view) = &self.diff_pane.diff_view {
            view.state.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn resume_review_note(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(draft) = self.review.composer.as_ref() else {
            return false;
        };
        if !draft.in_open_diff(self)
            || !self.diff_pane.diff_view.as_ref().is_some_and(|view| {
                view.ready.contains(&draft.path)
                    && !view.state.read(cx).is_file_collapsed(&draft.path)
            })
        {
            self.push_info(
                format!("Open the diff for {} to resume the draft.", draft.path),
                cx,
            );
            return false;
        }
        let draft = self.review.composer.as_mut().expect("draft was checked");
        draft.collapsed = false;
        draft.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn cancel_review_note(&mut self, cx: &mut Context<Self>) {
        self.review.composer = None;
        cx.notify();
    }

    /// A note is somebody's own writing and there is no undo behind it, so the cross
    /// asks rather than removes. The answer lives in the window rather than in the
    /// card, because the dialog is what is on screen while the question stands.
    pub(crate) fn request_delete_review_note(
        &mut self,
        checkout_id: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        self.review.delete_confirmation = Some((checkout_id.to_owned(), id.to_owned()));
        cx.notify();
    }

    pub(crate) fn cancel_delete_review_note(&mut self, cx: &mut Context<Self>) {
        self.review.delete_confirmation = None;
        cx.notify();
    }

    pub(crate) fn confirm_delete_review_note(&mut self, cx: &mut Context<Self>) {
        let Some((checkout_id, id)) = self.review.delete_confirmation.take() else {
            return;
        };
        self.delete_review_note(&checkout_id, &id, cx);
    }

    pub(crate) fn copy_review_note(&mut self, checkout_id: &str, id: &str, cx: &mut Context<Self>) {
        let Some(note) = self
            .review
            .notes
            .get(checkout_id)
            .and_then(|notes| notes.iter().find(|note| note.id == id))
        else {
            return;
        };
        let markdown = review::build_note_markdown(note, crate::document::syntax_language);
        let message = if note.outdated {
            "Note copied. Its anchor changed since it was written."
        } else {
            "Note copied to clipboard."
        };
        if self.write_review_clipboard(markdown, cx) {
            self.push_info(message, cx);
        }
    }

    // GPUI doesn't report a failed write. Verify the text before retiring any notes.
    fn write_review_clipboard(&mut self, markdown: String, cx: &mut Context<Self>) -> bool {
        cx.write_to_clipboard(ClipboardItem::new_string(markdown.clone()));
        if cx.read_from_clipboard().and_then(|item| item.text()) == Some(markdown) {
            true
        } else {
            self.push_error(
                "Couldn’t verify the clipboard. Your notes are unchanged.",
                cx,
            );
            false
        }
    }

    pub(crate) fn delete_review_note(
        &mut self,
        checkout_id: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .review
            .notes
            .get(checkout_id)
            .and_then(|notes| notes.iter().find(|note| note.id == id))
            .map(|note| note.path.clone());
        if let Some(path) = path {
            self.review
                .anchor_hashes
                .remove(&(checkout_id.to_owned(), path));
        }
        if let Some(notes) = self.review.notes.get_mut(checkout_id) {
            notes.retain(|note| note.id != id);
        }
        // A note that is gone takes its lines with it: the mark belongs to the
        // note, so a note that is not there owns nothing.
        if self.review.marked.as_deref() == Some(id) {
            self.review.marked = None;
        }
        if self
            .review
            .composer
            .as_ref()
            .is_some_and(|draft| draft.editing_id.as_deref() == Some(id))
        {
            self.review.composer = None;
        }
        cx.notify();
    }

    pub(crate) fn accept_outdated_note(
        &mut self,
        checkout_id: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(saved) = self
            .review
            .notes
            .get(checkout_id)
            .and_then(|notes| notes.iter().find(|note| note.id == id))
        else {
            return;
        };
        let Some(code) = Source::load(self, &saved.path)
            .filter(|source| source.checkout == checkout_id)
            .and_then(|source| source.code(note_span(saved)).ok())
        else {
            self.push_info(
                "The original range is unavailable. Keep the note as outdated.",
                cx,
            );
            return;
        };
        if let Some(note) = self
            .review
            .notes
            .get_mut(checkout_id)
            .and_then(|notes| notes.iter_mut().find(|note| note.id == id))
        {
            note.code_hash = review_anchor_hash(&code);
            note.code = code;
            note.outdated = false;
            cx.notify();
        }
    }

    pub(crate) fn open_review_clear_confirmation(&mut self, cx: &mut Context<Self>) {
        if self.navigation.review_storage == ReviewStorage::Default {
            self.review.clear_confirmation = true;
            cx.notify();
        }
    }

    pub(crate) fn cancel_review_clear(&mut self, cx: &mut Context<Self>) {
        self.review.clear_confirmation = false;
        cx.notify();
    }

    pub(crate) fn clear_review_exports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.clearing {
            return;
        }
        self.review.clear_confirmation = false;
        // The default cache is one folder under the home directory that every checkout
        // writes to, so which checkout is being cleared is not what this action acts
        // on: it needs a checkout to resolve, and the panel is opened from the title
        // bar, where no diff is open.
        let checkout_id = self
            .diff_pane
            .open_diff
            .as_ref()
            .map(|(id, _)| id.clone())
            .or_else(|| self.navigation.active_checkout.clone());
        let Some(checkout_id) = checkout_id else {
            cx.notify();
            return;
        };
        let Some(checkout) = self.navigation.checkout(&checkout_id).cloned() else {
            self.push_error("The checkout for this review is no longer available.", cx);
            cx.notify();
            return;
        };
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == checkout.repo_id)
            .cloned()
        else {
            self.push_error("The repository for this review is no longer available.", cx);
            cx.notify();
            return;
        };
        let storage = self.navigation.review_storage;
        self.review.clearing = true;
        cx.notify();
        let worker = cx.background_executor().spawn(async move {
            muster_core::files::clear_review_exports(&repo, &checkout, storage)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |app, cx| {
                app.review.clearing = false;
                match result {
                    Ok(count) => app.push_info(
                        format!(
                            "Cleared {count} review export{}.",
                            if count == 1 { "" } else { "s" }
                        ),
                        cx,
                    ),
                    Err(error) => app.push_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn review_clear_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.review.clear_confirmation {
            return None;
        }
        let roles = Roles::of(cx);
        let cancel = cx.weak_entity();
        let cancel_for_escape = cx.weak_entity();
        let clear = cx.weak_entity();
        Some(
            Dialog::new(cx)
                .bg(roles.surface_raised)
                .border_color(roles.border_strong)
                .width(px(440.))
                .title("Clear review exports?")
                .content(|content: DialogContent, _, _| {
                    content.child(
                        div().text_size(px(12.)).child(
                            format!("This deletes only timestamped Markdown exports with Muster's ownership marker in ~/{}/tmp/reviews. Every checkout writes there, so this clears the cache for all of them. Exports inside a checkout are never cleared here.", muster_core::profile::Profile::active().directory()),
                        ),
                    )
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-clear-review-exports")
                                .label("Cancel")
                                .on_click(move |_, _, cx| {
                                    let _ = cancel.update(cx, |app, cx| {
                                        app.cancel_review_clear(cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("confirm-clear-review-exports")
                                .danger()
                                .label("Delete exports")
                                .on_click(move |_, window, cx| {
                                    let _ = clear.update(cx, |app, cx| {
                                        app.clear_review_exports(window, cx);
                                    });
                                }),
                        ),
                )
                .on_cancel(move |_, _, cx| {
                    let _ = cancel_for_escape.update(cx, |app, cx| {
                        app.cancel_review_clear(cx);
                    });
                    false
                })
                .into_any_element(),
        )
    }

    /// What deleting a note costs, said before it is done: it leaves the review, so a
    /// later export or a sent review does not carry it, and it cannot be undone.
    pub(crate) fn review_delete_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (checkout, id) = self.review.delete_confirmation.as_ref()?;
        let target = self
            .review
            .notes
            .get(checkout)
            .into_iter()
            .flatten()
            .find(|note| &note.id == id)
            .map(|note| {
                let side = note.side.as_str();
                let start = note.line_start;
                let range = match note.line_end {
                    Some(end) if end > start => format!("{side} lines {start}–{end}"),
                    _ => format!("{side} line {start}"),
                };
                format!("{} · {range}", note.path)
            });
        let roles = Roles::of(cx);
        let cancel = cx.weak_entity();
        let cancel_for_escape = cx.weak_entity();
        let delete = cx.weak_entity();
        Some(
            Dialog::new(cx)
                .bg(roles.surface_raised)
                .border_color(roles.border_strong)
                .width(px(440.))
                .title("Delete this note?")
                .content(move |content: DialogContent, _, _| {
                    let mut body = div().flex().flex_col().gap_2().text_size(px(13.));
                    if let Some(target) = target.as_ref() {
                        body = body.child(
                            div()
                                .id("review-delete-target")
                                .test_support()
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_start()
                                .aria_label(target.clone())
                                .child(target.clone())
                                .resting_tooltip(target.clone()),
                        );
                    }
                    content.child(body.child(div().text_color(roles.text_muted).child(
                        "Future reviews won’t include this note. Deleting it can’t be undone.",
                    )))
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-delete-review-note")
                                .label("Cancel")
                                .on_click(move |_, _, cx| {
                                    let _ = cancel.update(cx, |app, cx| {
                                        app.cancel_delete_review_note(cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("confirm-delete-review-note")
                                .danger()
                                .label("Delete note")
                                .on_click(move |_, _, cx| {
                                    let _ = delete.update(cx, |app, cx| {
                                        app.confirm_delete_review_note(cx);
                                    });
                                }),
                        ),
                )
                .on_cancel(move |_, _, cx| {
                    let _ = cancel_for_escape.update(cx, |app, cx| {
                        app.cancel_delete_review_note(cx);
                    });
                    false
                })
                .into_any_element(),
        )
    }

    pub(crate) fn set_review_storage(&mut self, storage: ReviewStorage, cx: &mut Context<Self>) {
        if self.navigation.review_storage == storage {
            return;
        }
        self.navigation.review_storage = storage;
        self.persist();
        cx.notify();
    }

    pub(crate) fn toggle_include_outdated(&mut self, cx: &mut Context<Self>) {
        self.review.include_outdated = !self.review.include_outdated;
        cx.notify();
    }

    /// Apply an export's answer to the snapshots it captured, even if the user
    /// switched checkout or kept editing while the file was being written.
    pub(crate) fn finish_review_export(
        &mut self,
        checkout_id: &str,
        completed: &HashSet<String>,
        note_paths: HashSet<String>,
        result: Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.review.exporting = false;
        match result {
            Ok(path) => {
                self.complete_review_notes(checkout_id, completed, cx);

                // Keep the receipt visible after the pending notes are gone.
                self.review.exported = Some(ExportedReview {
                    checkout_id: checkout_id.to_owned(),
                    path,
                    note_paths,
                });
            }
            Err(error) => self.push_error(error, cx),
        }
        cx.notify();
    }

    pub(crate) fn copy_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_review_export(ReviewOutput::Clipboard, window, cx);
    }

    pub(crate) fn export_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_review_export(ReviewOutput::File, window, cx);
    }

    fn start_review_export(
        &mut self,
        output: ReviewOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.output_busy() {
            return;
        }
        let Some((checkout_id, _)) = self.diff_pane.open_diff.as_ref() else {
            return;
        };
        let checkout_id = checkout_id.clone();
        let Some(checkout) = self.navigation.checkout(&checkout_id).cloned() else {
            self.push_error("The checkout for this review is no longer available.", cx);
            return;
        };
        let Some(repo) = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == checkout.repo_id)
            .cloned()
        else {
            self.push_error("The repository for this review is no longer available.", cx);
            return;
        };
        let (date, timestamp) = match review::local_review_timestamp() {
            Ok(time) => time,
            Err(error) => {
                self.push_error(error, cx);
                return;
            }
        };
        let notes = self
            .review
            .included_notes(&checkout_id)
            .cloned()
            .collect::<Vec<_>>();
        if notes.is_empty() {
            self.push_error("There are no review notes to export.", cx);
            return;
        }
        let origin = self.effective_origin(&checkout_id);
        let range = self.review_range(&checkout, &origin);
        let include_outdated = self.review.include_outdated;
        self.review.exporting = true;
        cx.notify();
        let storage = self.navigation.review_storage;
        let worker = cx.background_executor().spawn(async move {
            // Verify even collapsed and unopened files against the requested
            // origin. No I/O failure may silently produce a partial review.
            let mut notes = notes;
            let stale = revalidate_review(&repo, &checkout, &origin, &mut notes)?;
            if !include_outdated {
                notes.retain(|note| !note.outdated);
            }
            let completed: HashSet<_> = notes.iter().map(review::review_note_key).collect();
            if completed.is_empty() {
                return Ok((stale, completed, None));
            }
            let markdown = review_markdown(&notes, &range, &date);
            let result = match output {
                ReviewOutput::Clipboard => PreparedReview::Copy(markdown),
                ReviewOutput::File => {
                    let note_paths = notes.iter().map(|note| note.path.clone()).collect();
                    let receipt = muster_core::files::export_review_with_receipt(
                        &repo, &checkout, storage, &timestamp, &markdown,
                    );
                    PreparedReview::File(note_paths, receipt)
                }
            };
            Ok::<_, String>((stale, completed, Some(result)))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |app, cx| {
                app.review.exporting = false;
                cx.notify();
                let (stale, completed, result) = match result {
                    Ok(verified) => verified,
                    Err(error) => {
                        app.push_error(format!("Could not verify the review. {error}"), cx);
                        return;
                    }
                };
                if let Some(notes) = app.review.notes.get_mut(&checkout_id) {
                    for note in notes {
                        if stale.contains(&review::review_note_key(note)) {
                            note.outdated = true;
                        }
                    }
                }
                match result {
                    None => app.push_info(
                        "All included notes are now outdated. Review them before exporting.", cx,
                    ),
                    Some(PreparedReview::Copy(markdown)) => {
                        if app.write_review_clipboard(markdown, cx) {
                            app.complete_review_notes(&checkout_id, &completed, cx);
                            app.push_info("Review copied to clipboard.", cx);
                        }
                    }
                    Some(PreparedReview::File(note_paths, receipt)) => {
                        let result = receipt.map(|receipt| {
                            if let Some(error) = receipt.exclusion_error {
                                log::warn!("Review export: {error}");
                                app.push_info(
                                    "Review saved. Git couldn’t exclude it, so it may appear in git status.", cx,
                                );
                            }
                            receipt.path
                        });
                        app.finish_review_export(&checkout_id, &completed, note_paths, result, cx);
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_hashes_are_cached_by_diff_revision() {
        let note = ReviewNote {
            id: "note-1".into(),
            checkout_id: "checkout-1".into(),
            path: "file.txt".into(),
            side: ReviewSide::Old,
            line_start: 1,
            line_end: None,
            content: "Review this".into(),
            code: "original".into(),
            code_hash: review_anchor_hash("original"),
            outdated: false,
        };
        let notes = [note];
        let mut state = ReviewState::default();
        let first = cached_anchor_hashes(
            &mut state,
            "checkout-1",
            "file.txt",
            "revision-1",
            "@@ -1 +1 @@\n-original\n+new\n",
            &notes,
        );
        let key = note_span(&notes[0]);
        assert_eq!(first[&key], Some(review_anchor_hash("original")));

        let same_revision = cached_anchor_hashes(
            &mut state,
            "checkout-1",
            "file.txt",
            "revision-1",
            "@@ -1 +1 @@\n-replaced\n+new\n",
            &notes,
        );
        assert_eq!(same_revision, first);

        let new_revision = cached_anchor_hashes(
            &mut state,
            "checkout-1",
            "file.txt",
            "revision-2",
            "@@ -1 +1 @@\n-replaced\n+new\n",
            &notes,
        );
        assert_eq!(new_revision[&key], Some(review_anchor_hash("replaced")));
    }

    fn note(id: &str, content: &str) -> ReviewNote {
        ReviewNote {
            id: id.into(),
            checkout_id: "checkout-1".into(),
            path: "file.txt".into(),
            side: ReviewSide::New,
            line_start: 4,
            line_end: None,
            content: content.into(),
            code: "let a = 1;".into(),
            code_hash: review_anchor_hash("let a = 1;"),
            outdated: false,
        }
    }

    #[test]
    fn grouped_notes_keep_first_included_order_and_per_checkout_counts() {
        let mut state = ReviewState::default();
        let mut first = note("1", "outdated");
        first.outdated = true;
        let mut later = note("2", "current");
        later.path = "src/file.txt".into();
        let last = note("3", "second");
        state
            .notes
            .insert("checkout-1".into(), vec![first, later, last]);
        assert!(state.noted_paths("checkout-2").is_empty());
        assert_eq!(
            state.noted_paths("checkout-1"),
            [("src/file.txt", 1), ("file.txt", 1)]
        );
        state.include_outdated = true;
        assert_eq!(
            state.noted_paths("checkout-1"),
            [("file.txt", 2), ("src/file.txt", 1)]
        );
    }

    #[test]
    fn a_completed_review_removes_only_the_snapshots_it_saved() {
        let saved = note("saved", "done");
        let before_edit = note("edited", "before");
        let edited = note("edited", "after");
        let new = note("new", "still pending");
        let mut excluded = note("outdated", "not exported");
        excluded.outdated = true;
        let mut state = ReviewState::default();
        state.notes.insert(
            "checkout-1".into(),
            vec![saved.clone(), before_edit.clone(), excluded.clone()],
        );
        state.notes.insert("checkout-2".into(), vec![saved.clone()]);
        state.marked = Some(saved.id.clone());
        let snapshot: Vec<_> = state.included_notes("checkout-1").cloned().collect();
        assert_eq!(snapshot, [saved, before_edit]);
        assert_eq!(state.notes_for("checkout-1", None), snapshot.len());
        let completed = snapshot.iter().map(review::review_note_key).collect();

        // Save an edit and a new note while the original Markdown is in flight.
        let notes = state.notes.get_mut("checkout-1").unwrap();
        notes[1] = edited.clone();
        notes.push(new.clone());
        state.include_outdated = true;
        assert!(state.complete_notes("checkout-1", &completed));
        assert_eq!(state.notes["checkout-1"], vec![edited, excluded, new]);
        assert_eq!(state.notes_for("checkout-1", None), 3);
        assert_eq!(state.notes["checkout-2"].len(), 1);
        assert!(state.marked.is_none());
    }
}
