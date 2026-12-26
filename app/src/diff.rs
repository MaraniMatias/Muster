//! Retained, virtualized unified code review surface.
mod comment_lane;

use crate::review::range::{Edge, CHANGED};
use crate::{
    app::{
        DiffPane, FilesPanel, InspectorTab, TerminalWindow, ViewKind, ViewOpen, ViewPin,
        UI_FONT_FAMILY,
    },
    theme::Roles,
    tooltip::RestingTooltip,
};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffEvent, DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState,
};
use gpui_kit::component::Disableable;
use gpui_kit::component::Sizable;
use gpui_kit::component::Theme;
use gpui_kit::component::{
    input::Textarea,
    menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    popover::Popover,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, Anchor, AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt,
};
use muster_core::csv;
use muster_core::navigation::{ChangedFile, DiffOrigin};
use muster_core::review::{self, AnchorOutcome, ReviewSide};
use muster_core::workspace::{Repo, RepoKind};

use crate::table::{grid_element, Grid, GridMode};

pub(crate) const MAX_RETAINED_PATCH_BYTES: usize = 32 * 1024 * 1024;

/// The type a diff's own chrome is drawn at: Legacy's file header, one size for
/// the status letter, the path and the counts alike.
///
/// The toolkit draws that header at `text_sm()`, and the code below refines
/// over it, so this is the one place the size and the face are named. The code
/// rows keep the size they set for themselves, and so does a notice, which is
/// prose about the change and reads at the code's own size rather than at the
/// chrome's. The `@@` band is the one thing here this crate cannot reach: the
/// toolkit sets it at `text_xs()` with no prop and no theme field behind it.
pub(crate) const DIFF_CHROME_PX: f32 = 11.;

/// Only state from a matching checkout, scope and patch can be remounted.
/// Keep a lightweight source anchor even when the parsed viewer is evicted.
pub(crate) struct ParkedDiff {
    pub(crate) owner: (String, Option<String>),
    top: Option<DiffLinePosition>,
    selection: Option<(DiffLineRange, String)>,
    viewer: Option<DiffView>,
}

impl DiffPane {
    pub(crate) fn park_diff(&mut self, cx: &gpui_kit::App) {
        self.note_target = None;
        self.pending_note = None;
        let Some(mut view) = self.diff_view.take() else {
            return;
        };
        // Leaving while a previous return is loading must not overwrite the bookmark.
        if self.parked.iter().any(|p| p.owner == view.owner) {
            return;
        }
        view.comment_keys = None;
        view.drag = None;
        view.geometry = Default::default();
        let state = view.state.read(cx);
        let top = state
            .top_visible_line(DiffSide::Modified)
            .or_else(|| state.top_visible_line(DiffSide::Original));
        let selection = state.selected_lines().and_then(|range| {
            let (_, revision) = view
                .revisions
                .iter()
                .find(|(p, _)| p == range.path().as_str())?;
            Some((range, revision.clone()))
        });
        self.parked.push(ParkedDiff {
            owner: view.owner.clone(),
            top,
            selection,
            viewer: Some(view),
        });
        // Bound the cost of retaining parsed files independently of the Git read queue.
        let mut remaining = MAX_RETAINED_PATCH_BYTES;
        for (i, parked) in self.parked.iter_mut().rev().enumerate() {
            if let Some(view) = &parked.viewer {
                if i >= 6 || view.source_bytes > remaining {
                    parked.viewer = None;
                } else {
                    remaining -= view.source_bytes;
                }
            }
        }
    }
}

/// Individual files and All changes share the same viewer implementation.
pub(crate) struct DiffView {
    owner: (String, Option<String>),
    revisions: Vec<(String, String)>,
    pub(crate) state: Entity<DiffState>,
    pub(crate) parse_errors: std::collections::HashMap<String, String>,
    pub(crate) ready: std::rc::Rc<std::collections::HashSet<String>>,
    // Same order and revision as DiffState::files, including unloaded slots.
    lane_rows: Vec<comment_lane::MarkerRows>,
    has_context: bool,
    header_stats: DiffStats,
    drag: Option<comment_lane::Drag>,
    geometry: comment_lane::Layout,
    resume_composer: bool,
    /// Scroll cursor only. Never replace the reader’s selection or a draft mark.
    pub(crate) note_cursor: Option<String>,
    _events: Subscription,
    comment_keys: Option<Subscription>,
    source_bytes: usize,
}

impl DiffView {
    // The viewer knows about hidden context, but only Git's sparse hunks
    // own review anchors. Missing notes remain attached to the file header.
    fn review_anchor(
        &self,
        note: &review::ReviewNote,
        cx: &gpui_kit::App,
    ) -> Option<DiffLinePosition> {
        let index = self
            .revisions
            .iter()
            .position(|(path, _)| path == &note.path)?;
        let marker = &self.lane_rows[index];
        let end = review_position(note);
        if marker.has_context
            && (!marker.contains(end.side(), note.line_start)
                || !marker.contains(end.side(), end.line()))
        {
            return None;
        }
        self.state.read(cx).has_line(&end).then_some(end)
    }

    pub(crate) fn shows_patch(
        &self,
        owner: &(String, Option<String>),
        path: &str,
        revision: &str,
    ) -> bool {
        &self.owner == owner
            && self.ready.contains(path)
            && self
                .revisions
                .iter()
                .any(|(p, r)| p == path && r == revision)
    }
}

/// What a change with no text to show says about itself.
///
/// "Binary file" is a fact about the encoding and nothing about the change: a
/// picture that was added, a picture that went away and a picture that was
/// replaced are three different things to somebody reviewing a branch. The format
/// comes from the bytes the diff refused to print and the direction from the
/// letter Git already put on the row, so the sentence names the change rather
/// than the encoding. A file that is not an image keeps saying what it is.
fn binary_notice(image: Option<muster_core::navigation::ImageFormat>, status: &str) -> String {
    let Some(format) = image else {
        return "Binary file; text diff is unavailable.".into();
    };
    match status.chars().next() {
        Some('?') | Some('A') => format!("Image added · {}.", format.name()),
        Some('D') => format!("Image removed · {}.", format.name()),
        _ => format!("Image changed · {}.", format.name()),
    }
}

/// Whether a changed file is still on disk to be read.
///
/// Git's own letter is the answer, and it is the letter already drawn on the row:
/// a change that removed the file puts `D` in one of its columns, and there is
/// nothing behind the path to open. Every other letter — added, modified,
/// renamed, untracked, conflicted — has bytes there. A path Git has said nothing
/// about is not known to be gone either, so it is offered and the read is what
/// says otherwise.
pub(crate) fn on_disk(status: &str) -> bool {
    !status.contains('D')
}

/// What the window knows about a checkout's change set, as far as a row's click
/// is concerned.
///
/// Line counts are not part of this. A checkout whose only change is one binary
/// file counts `+0 −0` and still has changes to read, so a figure of zero is not
/// an answer and an absent figure is not an answer either. The change list Git
/// was actually asked for is the answer, and it is one only once a read has
/// returned it.
enum ChangePresence {
    Present,
    Absent,
    /// No read has answered for this checkout.
    Unknown,
    /// A read answered that it could not tell.
    Failed,
}

/// A row click waiting for Git to say whether its checkout has a change set.
#[derive(Clone)]
pub(crate) struct RowChoice {
    checkout: String,
    /// The [`TerminalWindow::view_intent`] this click established.
    intent: u64,
}

/// One origin a change set can be measured from, as the chooser offers it.
///
/// The value is the origin itself and not the words that name it, so what the
/// chooser confirms is the choice rather than a string to be read back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DiffOriginChoice {
    pub(crate) origin: DiffOrigin,
    pub(crate) label: SharedString,
}

impl TerminalWindow {
    /// The Git status letter for one file of one checkout, or an empty string.
    ///
    /// The letter is already on the row and in the change list, so a notice that
    /// names a change reads the same one rather than asking Git again.
    fn git_status_status(&self, checkout: &str, path: &str) -> String {
        self.files_panel
            .git_status
            .get(checkout)
            .and_then(|status| status.files.iter().find(|file| file.path == path))
            .map(|file| file.status.clone())
            .unwrap_or_default()
    }

    /// The repository a checkout belongs to.
    ///
    /// The branches a repository holds are its own shape, so every checkout of a
    /// repository reads the same list.
    fn checkout_repo(&self, checkout: &str) -> Option<&Repo> {
        self.navigation
            .repos
            .iter()
            .find(|repo| repo.checkouts.iter().any(|entry| entry.id == checkout))
    }

    /// The name of the branch a checkout's changes are measured from by default.
    ///
    /// It is what the checkout's status knows, and the status is what this window
    /// has not read yet when the chooser is made.
    pub(crate) fn default_branch_name(&self, checkout: &str) -> String {
        self.files_panel
            .git_status
            .get(checkout)
            .map(|status| status.default_branch.clone())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                self.checkout_repo(checkout)
                    .and_then(|repo| repo.default_branch.clone())
            })
            .unwrap_or_else(|| "base".to_owned())
    }

    /// The closed chooser needs only the active label, not every local branch.
    pub(crate) fn diff_origin_label(&self, checkout: &str, origin: &DiffOrigin) -> String {
        match origin {
            DiffOrigin::DefaultBranch => self.default_branch_name(checkout),
            DiffOrigin::Staged => "Staged".into(),
            DiffOrigin::WorkingTree => "On disk".into(),
            DiffOrigin::Branch(name) => name.clone(),
        }
    }

    /// The origins the change set can be measured from, in the words the chooser
    /// offers them.
    ///
    /// A row is the branch itself, with nothing said about it: a row that says
    /// `main` names what the diff is against, and a word in front of it would
    /// only be a word the branch already says. The first row is the branch the
    /// changes are measured from by default, and that name is what the
    /// checkout's status knows — the status is what this window has not read
    /// yet when the picker is made. The repository's own branches follow the
    /// two answers this window has always offered, and the default branch is
    /// not among them: it is the first row.
    pub(crate) fn diff_origin_choices(&self, checkout: &str) -> Vec<DiffOriginChoice> {
        let repo = self.checkout_repo(checkout);
        let base = self.default_branch_name(checkout);
        let mut choices = vec![
            DiffOriginChoice {
                origin: DiffOrigin::DefaultBranch,
                label: base.clone().into(),
            },
            DiffOriginChoice {
                origin: DiffOrigin::Staged,
                label: self.diff_origin_label(checkout, &DiffOrigin::Staged).into(),
            },
            DiffOriginChoice {
                origin: DiffOrigin::WorkingTree,
                label: self
                    .diff_origin_label(checkout, &DiffOrigin::WorkingTree)
                    .into(),
            },
        ];
        let default = repo.and_then(|repo| repo.default_branch.as_deref());
        for branch in repo
            .map(|repo| repo.branches.as_slice())
            .unwrap_or_default()
        {
            if branch == &base || Some(branch.as_str()) == default {
                continue;
            }
            choices.push(DiffOriginChoice {
                origin: DiffOrigin::Branch(branch.clone()),
                label: branch.clone().into(),
            });
        }
        choices
    }

    /// The origin a checkout's change set is measured from.
    ///
    /// The window's origin names a branch, and a branch belongs to one
    /// repository: a repository that holds no branch by that name has no base to
    /// offer, so its change set is measured from its own default branch. The
    /// branch that is the default branch is that branch under another name. The
    /// chooser is drawn for one checkout, so it shows the origin that checkout is
    /// measured against rather than a branch it does not hold.
    pub(crate) fn effective_origin(&self, checkout: &str) -> DiffOrigin {
        if let Some(status) = self.files_panel.git_status.get(checkout)
            && status.requested_origin == self.diff_pane.diff_origin
        {
            return status.origin.clone();
        }
        match &self.diff_pane.diff_origin {
            DiffOrigin::Branch(name) => {
                let held = self
                    .checkout_repo(checkout)
                    .is_some_and(|repo| repo.branches.iter().any(|branch| branch == name));
                let default = self.default_branch_name(checkout);
                if held && name != &default {
                    self.diff_pane.diff_origin.clone()
                } else {
                    DiffOrigin::DefaultBranch
                }
            }
            origin => origin.clone(),
        }
    }

    /// What a checkout's change set is compared, as named by the diff header.
    ///
    /// The origin says what the changes are measured from and the checkout's own
    /// branch is what they are measured on, so the two are named as the two sides
    /// they are: `main ← feature`. The working tree's own answer has no branch to
    /// name against, and a checkout whose status this window has not read has
    /// nothing to compare yet, so each says what it does know.
    pub(crate) fn diff_comparison_label(&self, checkout: &str) -> String {
        let Some(status) = self.files_panel.git_status.get(checkout) else {
            return "All changes".to_owned();
        };
        let base = match self.effective_origin(checkout) {
            DiffOrigin::WorkingTree => return "All changes · On disk".to_owned(),
            DiffOrigin::Staged => return "All changes · Staged".to_owned(),
            DiffOrigin::DefaultBranch => self.default_branch_name(checkout),
            DiffOrigin::Branch(name) => name,
        };
        // A detached HEAD has no branch to name, so the commit it is on is the
        // thing the change set is compared on.
        let head = status
            .branch
            .clone()
            .or_else(|| status.head.clone())
            .unwrap_or_default();
        if head.is_empty() || head == base {
            format!("All changes · {base}")
        } else {
            format!("All changes · {base} ← {head}")
        }
    }

    /// Measure the change set from another origin.
    ///
    /// Every change list and every diff in this window was read against the
    /// origin it was asked for, so choosing another one asks for them again
    /// rather than changing what is on screen: the answers that arrive replace
    /// the ones they were read against, and the ones on screen stay until then.
    pub(crate) fn set_diff_origin(&mut self, origin: DiffOrigin, cx: &mut Context<Self>) {
        if self.diff_pane.diff_origin == origin {
            return;
        }
        self.diff_pane.diff_origin = origin;
        self.diff_pane.parked.clear();
        // A read that is on its way was asked for the other origin, so its answer
        // is about another change set and must not be drawn.
        self.files_panel.git_diff_request.clear();
        // Every checkout's change list is read against an origin too.
        let checkouts = self
            .navigation
            .repos
            .iter()
            .flat_map(|repo| repo.checkouts.iter())
            .filter(|checkout| {
                !checkout.is_missing && !self.navigation.archived.contains(&checkout.id)
            })
            .map(|checkout| checkout.id.clone())
            .collect::<Vec<_>>();
        for id in checkouts {
            self.request_git_status(&id, cx);
        }
        // The figures on the workdir rows are counted against an origin as well.
        self.refresh_diff_totals(cx);
        cx.notify();
    }
}

fn placeholder(path: &str) -> DiffFile {
    let old = serde_json::to_string(&format!("a/{path}")).expect("a filename is JSON text");
    let new = serde_json::to_string(&format!("b/{path}")).expect("a filename is JSON text");
    DiffFile::parse(&format!("diff --git {old} {new}\n"))
        .expect("quoted file header")
        .remove(0)
}

/// The gesture a file's header row carries: open the file's diff, or close it.
///
/// The toolkit's `Diff` answers a click on its chevron with
/// `toggle_file_collapsed`, which is private to the crate and emits the event
/// the window listens for. A row of the window's own therefore folds or unfolds
/// the same state itself and then says so, so both answers are one transition
/// rather than two.
struct ToggleDiffFile {
    state: Entity<DiffState>,
    weak: gpui_kit::WeakEntity<TerminalWindow>,
    checkout: String,
    path: String,
}

impl ToggleDiffFile {
    fn apply(&self, cx: &mut gpui_kit::App) {
        // The chevron's own gesture: whatever the file is now, the click makes
        // it the other thing.
        let opening = self.state.read(cx).is_file_collapsed(&self.path);
        self.state.update(cx, |state, cx| {
            state.set_file_collapsed(&self.path, !opening, cx)
        });
        let _ = self.weak.update(cx, |app, cx| {
            if opening {
                app.expand_diff_file(&self.checkout, &self.path, cx);
            } else {
                app.diff_pane
                    .collapse_diff_file(&mut app.files_panel, &self.checkout, &self.path);
            }
            cx.notify();
        });
    }
}

impl TerminalWindow {
    /// Whether Git answers for this checkout at all.
    ///
    /// A plain directory has no change set to have, which the panel already says
    /// in as many words. That is a known answer rather than a missing one, so it
    /// is settled here instead of waiting for a read nobody will make.
    fn is_git_checkout(&self, checkout: &str) -> bool {
        self.navigation.repos.iter().any(|repo| {
            repo.kind == RepoKind::Git && repo.checkouts.iter().any(|item| item.id == checkout)
        })
    }

    /// What Git's own change list says about a checkout, and how sure the window is.
    ///
    /// A failed read is the newest answer the window holds about a checkout, so
    /// it outranks the list it is still holding: a read that failed after a clean
    /// one never said the checkout is clean, and one that failed after a dirty
    /// one never said the change set is still there. The list is kept for what
    /// is drawn — the panel shows it under the failure — and is not an answer to
    /// a question asked after the failure.
    fn change_presence(&self, checkout: &str) -> ChangePresence {
        if !self.is_git_checkout(checkout) {
            return ChangePresence::Absent;
        }
        if self.files_panel.git_status_errors.contains_key(checkout) {
            return ChangePresence::Failed;
        }
        match self.files_panel.git_status.get(checkout) {
            Some(status) if status.files.is_empty() => ChangePresence::Absent,
            Some(_) => ChangePresence::Present,
            None => ChangePresence::Unknown,
        }
    }

    /// Apply a row click that had to wait for Git, if it is still what the person
    /// last asked for.
    ///
    /// The read answers after the click, and the window does not stand still while
    /// it runs: another row, a terminal, or a file in the tree has already said
    /// what should be on screen. An answer that arrives after any of those is
    /// dropped rather than allowed to put a change set, or the keyboard, over it.
    pub(crate) fn settle_row_choice(&mut self, cx: &mut Context<Self>) {
        let Some(choice) = self.diff_pane.pending_row_choice.clone() else {
            return;
        };
        if choice.intent != self.view_intent {
            self.diff_pane.pending_row_choice = None;
            return;
        }
        match self.change_presence(&choice.checkout) {
            ChangePresence::Present => {
                self.diff_pane.pending_row_choice = None;
                self.files_panel.inspector_tab = InspectorTab::Changes;
                self.open_changes(&choice.checkout, None, cx);
            }
            ChangePresence::Absent => {
                self.diff_pane.pending_row_choice = None;
                // Nothing central is open, so the next frame hands the keyboard to
                // the terminal rather than this background answer taking it.
                self.frame.focus_pending = true;
            }
            ChangePresence::Failed => {
                self.diff_pane.pending_row_choice = None;
                let error = self
                    .files_panel
                    .git_status_errors
                    .get(&choice.checkout)
                    .cloned()
                    .unwrap_or_default();
                self.push_error(
                    format!("Could not read the changes of this worktree: {error}"),
                    cx,
                );
            }
            // Another checkout's read answered, or this one is still on its way.
            ChangePresence::Unknown => {}
        }
    }
}

struct DiffStat {
    index: usize,
    status: String,
    added: Option<u64>,
    removed: Option<u64>,
}

type DiffStats = std::rc::Rc<std::collections::HashMap<String, DiffStat>>;

// Status can change without a new patch revision. Check the current answer by
// row so unchanged frames need neither path hashing nor new owned strings.
fn sync_header_stats(stats: &mut DiffStats, files: &[ChangedFile]) {
    if stats.len() == files.len()
        && stats.iter().all(|(path, stat)| {
            files.get(stat.index).is_some_and(|file| {
                file.path == *path
                    && file.status == stat.status
                    && file.additions == stat.added
                    && file.deletions == stat.removed
            })
        })
    {
        return;
    }
    *stats = std::rc::Rc::new(
        files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let stat = DiffStat {
                    index,
                    status: file.status.clone(),
                    added: file.additions,
                    removed: file.deletions,
                };
                (file.path.clone(), stat)
            })
            .collect(),
    );
}

// The header row of a file: the letter, the path and the counts, and
// the row itself is the file's collapse control.
//
// The copy that is pinned at the top of the pane is a second element,
// so it is named apart from the row in the list: two elements with one
// id are one ambiguous target.
fn diff_file_header_row(
    file: &DiffFile,
    pinned: bool,
    stats: &DiffStats,
    header_state: &Entity<DiffState>,
    header_weak: &gpui_kit::WeakEntity<TerminalWindow>,
    header_id: &str,
    roles: Roles,
) -> AnyElement {
    let (status, added, removed) = stats
        .get(file.path().as_str())
        .map(|stat| (stat.status.as_str(), stat.added, stat.removed))
        .unwrap_or_default();
    let marker = crate::inspector::change_marker(status);
    let path = file.path().to_string();
    let (parent, name) = path
        .rsplit_once('/')
        .map_or(("", path.as_str()), |(folder, name)| {
            (&path[..=folder.len()], name)
        });
    // The pinned copy is named in a namespace of its own rather than
    // with a suffix: a suffix is a name a file can have, so the copy
    // of `a.rs` and the row of `a.rs-pinned` would be one id.
    let copy = if pinned { "pinned-" } else { "" };
    let menu = crate::inspector::path_menu(header_id, &path, on_disk(status), header_weak);
    let toggle = ToggleDiffFile {
        state: header_state.clone(),
        weak: header_weak.clone(),
        checkout: header_id.to_owned(),
        path: path.clone(),
    };
    div()
        .id(format!("diff-{copy}file-{path}"))
        .test_support()
        // Keep syntax from showing through the pinned copy.
        .when(pinned, |row| {
            row.bg(roles.content)
                .border_b_1()
                .border_color(roles.border_strong)
        })
        .cursor_pointer()
        // The row is the file's collapse control, the way the
        // chevron beside it is: one gesture and one meaning, on
        // every pixel of the row rather than on sixteen of them.
        .w_full()
        .flex_1()
        .flex()
        .items_center()
        .on_click(move |_, _, cx| toggle.apply(cx))
        .min_w_0()
        .gap(px(6.))
        .when(!marker.is_empty(), |row| {
            row.child(
                div()
                    .id(format!("diff-{copy}status-{}", file.path()))
                    .test_support()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(match marker.as_str() {
                        "A" => roles.status.success,
                        "D" => roles.status.danger_text,
                        _ => roles.text_muted,
                    })
                    .child(marker),
            )
        })
        .child(crate::file_icons::element(
            format!("diff-{copy}icon-{path}"),
            name,
            false,
            px(crate::theme::compact::ICON),
            &roles,
        ))
        .child(
            div()
                .id(format!("diff-{copy}path-{}", file.path()))
                .test_support()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .overflow_hidden()
                .text_size(px(12.))
                .aria_label(path.clone())
                .when(!parent.is_empty(), |line| {
                    line.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(roles.text_muted)
                            .child(parent.to_owned()),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .resting_tooltip(path.clone()),
        )
        .when_some(added.filter(|n| *n != 0), |row, n| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(roles.status.success)
                    .child(format!("+{n}")),
            )
        })
        .when_some(removed.filter(|n| *n != 0), |row, n| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(roles.status.danger_text)
                    .child(format!("−{n}")),
            )
        })
        .child({
            let weak = header_weak.clone();
            let relative = path.clone();
            Button::new(format!("diff-{copy}copy-path-{path}"))
                .ghost()
                .xsmall()
                .compact()
                .flex_shrink_0()
                .icon(IconName::Copy)
                .accessibility_label(format!("Copy relative path: {path}"))
                .resting_tooltip("Copy relative path")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(relative.clone()));
                    let _ =
                        weak.update(cx, |app, cx| app.push_info("Path copied to clipboard", cx));
                })
        })
        .when(on_disk(status), |row| {
            let weak = header_weak.clone();
            let checkout_id = header_id.to_owned();
            row.child(
                Button::new(format!("diff-{copy}open-file-{path}"))
                    .ghost()
                    .xsmall()
                    .compact()
                    .flex_shrink_0()
                    .icon(IconName::SquareArrowOutUpRight)
                    .accessibility_label(format!("Open {path} in editor"))
                    .resting_tooltip("Open in editor")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = weak.update(cx, |app, cx| {
                            if app.navigation.active_checkout.as_ref() != Some(&checkout_id)
                                || !on_disk(&app.git_status_status(&checkout_id, &path))
                            {
                                return;
                            }
                            if let Some((repo, checkout)) = app.document_source(&checkout_id) {
                                app.request_document(repo, checkout, path.clone(), window, cx);
                            }
                        });
                    }),
            )
        })
        .context_menu(menu)
        .into_any_element()
}

fn review_position(note: &muster_core::review::ReviewNote) -> DiffLinePosition {
    DiffLinePosition::new(
        note.path.clone(),
        match note.side {
            ReviewSide::Old => DiffSide::Original,
            ReviewSide::New => DiffSide::Modified,
        },
        note.line_end.unwrap_or(note.line_start),
    )
}

fn review_card_heading(
    icon: IconName,
    label: &'static str,
    ink: gpui_kit::Hsla,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .text_color(ink)
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(gpui_kit::component::Icon::new(icon).size(px(crate::theme::compact::ICON)))
        .child(label)
}

fn review_card_range(side: &str, start: usize, end: usize) -> String {
    if start == end {
        format!("{side} line {start}")
    } else {
        format!("{side} lines {start}–{end}")
    }
}

fn edge_controls(
    edge: Edge,
    steps: [Result<(), &'static str>; 2],
    weak: &gpui_kit::WeakEntity<TerminalWindow>,
) -> impl IntoElement {
    let (name, ids, shortcut) = match edge {
        Edge::Start => (
            "start",
            ["review-start-up", "review-start-down"],
            "Ctrl+Alt",
        ),
        Edge::End => (
            "end",
            ["review-end-up", "review-end-down"],
            "Ctrl+Alt+Shift",
        ),
    };
    div()
        .flex()
        .relative()
        .flex_none()
        .items_center()
        .keep_text_selection(ids[0])
        .children(
            [
                (-1, "up", IconName::ChevronUp),
                (1, "down", IconName::ChevronDown),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (delta, direction, icon))| {
                let weak = weak.clone();
                let label = format!("Move comment {name} {direction}");
                let help = match steps[index] {
                    Ok(()) => format!("{shortcut}+{direction}"),
                    Err(reason) if reason == crate::review::range::OTHER_SIDE => {
                        "Stay on this side of the diff".to_owned()
                    }
                    Err(reason) => reason.to_owned(),
                };
                Button::new(ids[index])
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .accessibility_label(label)
                    .disabled(steps[index].is_err())
                    .resting_tooltip(help)
                    .on_click(move |_, window, cx| {
                        let _ = weak
                            .update(cx, |app, cx| app.step_review_edge(edge, delta, window, cx));
                    })
            }),
        )
}

fn review_composer_card(
    composer: ComposerInputs<'_>,
    annotation_weak: &gpui_kit::WeakEntity<TerminalWindow>,
    roles: Roles,
) -> AnyElement {
    let Some(input) = composer.input else {
        return div().into_any_element();
    };
    let range_view = annotation_weak.clone();
    let suggest = annotation_weak.clone();
    let (suggest_disabled, suggest_help) = composer.suggest;
    let save = annotation_weak.clone();
    let cancel = annotation_weak.clone();
    let (start, end) = composer.lines;
    let range = review_card_range(composer.side, start, end);
    if let Some(preview) = composer.collapsed_preview {
        let resume = annotation_weak.clone();
        let label = match (composer.stale, composer.editing) {
            (true, _) => "Outdated draft",
            _ if composer.suggestion => "Suggestion",
            (_, true) => "Unsaved edit",
            _ => "Draft",
        };
        return div()
            .id("review-collapsed-draft")
            .test_support()
            .font_family(UI_FONT_FAMILY)
            .mx(px(-4.))
            .max_w(px(680.))
            .min_w_0()
            .child(
                Button::new("resume-review-note")
                    .ghost()
                    .small()
                    .w_full()
                    .accessibility_label(format!("Resume {label}: {range}, {preview}"))
                    .resting_tooltip(if cfg!(target_os = "macos") {
                        "Resume writing (Option+Return)"
                    } else {
                        "Resume writing (Alt+Enter)"
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(review_card_heading(
                                IconName::ChevronRight,
                                label,
                                if composer.stale {
                                    roles.status.warning
                                } else {
                                    roles.accent
                                },
                            ))
                            .child(div().flex_none().text_color(roles.text_muted).child(range))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(roles.text)
                                    .child(preview.to_owned()),
                            )
                            .child(div().flex_none().child("Resume")),
                    )
                    .on_click(move |_, window, cx| {
                        let _ = resume.update(cx, |app, cx| app.resume_review_note(window, cx));
                    }),
            )
            .into_any_element();
    }
    let composer_can_save = composer.can_save;
    let draft_hint = if composer.stale && composer.editing && composer_can_save {
        "Original lines unavailable · Text edits only"
    } else if composer.stale {
        CHANGED
    } else if composer.suggestion {
        "Edit the code to propose a replacement. Save won’t change the file."
    } else {
        "Review uses the saved version"
    };
    let save_shortcut_hint = if cfg!(target_os = "macos") {
        "Cmd+Return to save"
    } else {
        "Ctrl+Return to save"
    };
    let escape = annotation_weak.clone();
    let collapse = annotation_weak.clone();
    div()
        .id("review-composer-card")
        .test_support()
        .font_family(UI_FONT_FAMILY)
        .text_xs()
        .text_color(roles.text_muted)
        .min_w_0()
        .max_w(px(680.))
        .mx(px(-4.))
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                let _ = escape.update(cx, |app, cx| app.collapse_review_note(window, cx));
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_color(roles.text)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(if composer.suggestion {
                            "Suggestion"
                        } else if composer.editing {
                            "Editing note"
                        } else {
                            "Comment"
                        }),
                )
                .child(
                    div()
                        .id("review-range-controls")
                        .test_support()
                        .relative()
                        .keep_text_selection("review-range-controls")
                        .child(
                            Popover::new("review-range-menu")
                                .w(px(212.))
                                .trigger(
                                    Button::new("review-composer-range")
                                        .ghost()
                                        .xsmall()
                                        .dropdown_caret(true)
                                        .label(range.clone())
                                        .accessibility_label(range)
                                        .resting_tooltip("Adjust line range"),
                                )
                                .content(move |_, _, _| {
                                    div().flex().flex_col().gap_1().children(
                                        [
                                            (
                                                "First line",
                                                "review-first-line",
                                                start,
                                                Edge::Start,
                                                composer.steps[0],
                                            ),
                                            (
                                                "Last line",
                                                "review-last-line",
                                                end,
                                                Edge::End,
                                                composer.steps[1],
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(label, id, number, edge, steps)| {
                                                let value = format!("{label}  {number}");
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .text_sm()
                                                    .child(
                                                        div()
                                                            .id(id)
                                                            .test_support()
                                                            .aria_label(value.clone())
                                                            .child(value),
                                                    )
                                                    .child(edge_controls(edge, steps, &range_view))
                                            },
                                        ),
                                    )
                                }),
                        ),
                )
                .when(composer.can_collapse, |header| {
                    header.child(
                        div().ml_auto().child(
                            Button::new("collapse-review-note")
                                .ghost()
                                .xsmall()
                                .icon(IconName::ChevronUp)
                                .label("Collapse")
                                .resting_tooltip("Collapse the draft (Esc)")
                                .on_click(move |_, window, cx| {
                                    let _ = collapse
                                        .update(cx, |app, cx| app.collapse_review_note(window, cx));
                                }),
                        ),
                    )
                }),
        )
        .child(
            Textarea::new(input)
                .small()
                .w_full()
                .mt_1()
                .bg(roles.surface_base)
                .px_2()
                .py_1()
                .font_family(if composer.suggestion {
                    crate::app::MONO_FONT_FAMILY
                } else {
                    UI_FONT_FAMILY
                })
                .text_size(px(crate::theme::compact::ROW_TEXT_PX))
                .text_color(roles.text)
                .aria_label(if composer.suggestion {
                    "Proposed replacement code"
                } else {
                    "Review comment"
                })
                .into_any_element(),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_1()
                .mt_1()
                .when(composer.suggestion, |row| {
                    let view = annotation_weak.clone();
                    row.child(
                        Button::new("review-use-comment")
                            .ghost()
                            .small()
                            .label("Use comment")
                            .resting_tooltip("Keep edited text as a comment")
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |app, cx| app.comment_instead(window, cx));
                            }),
                    )
                })
                .when(!composer.suggestion, |row| {
                    row.child(
                        Button::new("review-insert-suggestion")
                            .ghost()
                            .small()
                            .label("Suggest code")
                            .accessibility_label("Suggest a replacement for the selected lines")
                            .disabled(suggest_disabled)
                            .resting_tooltip(suggest_help)
                            .on_click(move |_, window, cx| {
                                let _ = suggest
                                    .update(cx, |app, cx| app.suggest_review_changes(window, cx));
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .ml_auto()
                        .gap_1()
                        .child(
                            Button::new("cancel-review-note")
                                .ghost()
                                .small()
                                .label("Cancel")
                                .resting_tooltip("Discard unsaved changes")
                                .on_click(move |_, _, cx| {
                                    let _ = cancel.update(cx, |app, cx| app.cancel_review_note(cx));
                                }),
                        )
                        .child(
                            div()
                                .id("review-composer-save-shortcut")
                                .test_support()
                                .aria_label(save_shortcut_hint)
                                .child(if cfg!(target_os = "macos") {
                                    "⌘↵"
                                } else {
                                    "Ctrl+Enter"
                                }),
                        )
                        .child(
                            Button::new("save-review-note")
                                .primary()
                                .small()
                                .label("Save")
                                .disabled(!composer_can_save)
                                .resting_tooltip(if composer_can_save {
                                    save_shortcut_hint
                                } else if composer.stale {
                                    CHANGED
                                } else if composer.suggestion {
                                    "Change the replacement before saving."
                                } else {
                                    "Write a note before saving."
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = save.update(cx, |app, cx| app.save_review_note(cx));
                                }),
                        ),
                ),
        )
        .when(
            composer.editing || composer.stale || composer.suggestion,
            |card| {
                card.child(
                    div()
                        .id("review-draft-hint")
                        .test_support()
                        .when(composer.stale, |hint| hint.text_color(roles.status.warning))
                        .aria_label(draft_hint)
                        .child(draft_hint),
                )
            },
        )
        .into_any_element()
}

fn review_note_card(
    note: &muster_core::review::ReviewNote,
    outcome: AnchorOutcome,
    include_outdated: bool,
    current: bool,
    annotation_weak: &gpui_kit::WeakEntity<TerminalWindow>,
    checkout_id: &str,
    roles: Roles,
) -> AnyElement {
    let note_id = note.id.clone();
    let checkout_id = checkout_id.to_owned();
    let edit = annotation_weak.clone();
    let copy = annotation_weak.clone();
    let accept = annotation_weak.clone();
    let delete = annotation_weak.clone();
    let range = review_card_range(
        note.side.as_str(),
        note.line_start,
        note.line_end.unwrap_or(note.line_start),
    );
    let mut card = div()
        .id(format!("review-card-{}", note.id))
        .test_support()
        .min_w_0()
        .mx(px(-4.))
        .px_2()
        .py_3()
        .rounded(px(crate::theme::compact::CONTROL_RADIUS))
        .border_1()
        .border_color(if note.outdated {
            roles.status.warning
        } else if current {
            roles.accent
        } else {
            roles.border_strong
        })
        .bg(roles.surface)
        .font_family(UI_FONT_FAMILY)
        .text_xs()
        .text_color(roles.text_muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(review_card_heading(
                            if current {
                                IconName::ChevronRight
                            } else {
                                IconName::MessageSquare
                            },
                            if note.content.is_suggestion() {
                                "Suggested replacement"
                            } else {
                                "Saved note"
                            },
                            if current {
                                roles.accent
                            } else {
                                roles.text_muted
                            },
                        ))
                        .child(div().min_w_0().text_color(roles.text_muted).child(range))
                        .id("review-note-heading")
                        .test_support()
                        .aria_selected(current),
                )
                .child({
                    let id = note_id.clone();
                    Button::new(format!("edit-review-{}", note.id))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Pencil)
                        .accessibility_label("Edit this note")
                        .resting_tooltip("Edit this note")
                        .on_click(move |_, window, cx| {
                            let _ = edit.update(cx, |app, cx| {
                                app.edit_review_note(&id, window, cx);
                            });
                        })
                })
                .child({
                    let (checkout, id) = (checkout_id.clone(), note_id.clone());
                    Button::new(format!("copy-review-{}", note.id))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .accessibility_label("Copy this note as Markdown")
                        .resting_tooltip("Copy this note as Markdown")
                        .on_click(move |_, _, cx| {
                            let _ = copy.update(cx, |app, cx| {
                                app.copy_review_note(&checkout, &id, cx);
                            });
                        })
                })
                .child({
                    let (checkout, id) = (checkout_id.clone(), note_id.clone());
                    Button::new(format!("delete-review-{}", note.id))
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .accessibility_label("Delete this note")
                        .resting_tooltip("Delete this note")
                        .on_click(move |_, _, cx| {
                            let _ = delete.update(cx, |app, cx| {
                                app.request_delete_review_note(&checkout, &id, cx);
                            });
                        })
                }),
        )
        .child(
            div()
                .py_1()
                .text_size(px(crate::theme::compact::ROW_TEXT_PX))
                .text_color(roles.text)
                .when(note.content.is_suggestion(), |text| {
                    text.font_family(crate::app::MONO_FONT_FAMILY)
                })
                .child(note.content.as_str().to_owned()),
        );
    if note.outdated {
        let message = if include_outdated {
            "Outdated · Included in review"
        } else {
            "Outdated · Excluded from review"
        };
        card = card.child(
            div()
                .id(format!("review-anchor-status-{}", note.id))
                .test_support()
                .aria_label(message)
                .text_color(roles.status.warning)
                .child(message),
        );
    } else if let Some(message) = match outcome {
        AnchorOutcome::Changed => Some("This anchor changed."),
        AnchorOutcome::Missing => Some("This line is no longer in the diff."),
        AnchorOutcome::Unknown => Some("This part of the diff is not loaded."),
        AnchorOutcome::Unchanged => None,
    } {
        card = card.child(div().text_color(roles.text_muted).child(message));
    }
    // Accepting a drifted anchor is a decision about the note rather
    // than a thing to do to it, so it stays a labelled action below
    // the note and is drawn only when there is an anchor to accept.
    if note.outdated {
        let id = note_id.clone();
        let checkout = checkout_id.clone();
        card = card.child(
            div().pt_1().child(
                Button::new(format!("accept-review-{}", note.id))
                    .ghost()
                    .small()
                    .label("Accept current lines")
                    .resting_tooltip("Keep this note on the lines it names")
                    .on_click(move |_, _, cx| {
                        let _ = accept.update(cx, |app, cx| {
                            app.accept_outdated_note(&checkout, &id, cx);
                        });
                    }),
            ),
        );
    }
    card.into_any_element()
}

fn diff_notice_row(
    path: String,
    message: String,
    retry: bool,
    mono: gpui_kit::Pixels,
    annotation_weak: &gpui_kit::WeakEntity<TerminalWindow>,
    id: &str,
    roles: Roles,
) -> AnyElement {
    let mut row = div().px_3().py_2().child(
        div()
            .id(format!("diff-notice-text-{path}"))
            .test_support()
            .text_size(mono)
            .text_color(roles.text_muted)
            .child(message),
    );
    if retry {
        let weak = annotation_weak.clone();
        let id = id.to_owned();
        row = row.child(
            Button::new(format!("retry-diff-{path}"))
                .small()
                .label("Retry")
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |app, cx| app.request_file_diff(&id, &path, cx));
                }),
        );
    }
    row.into_any_element()
}

type ComposerInputRef<'a> = Option<&'a Entity<gpui_kit::component::input::TextareaState>>;
struct ComposerInputs<'a> {
    input: ComposerInputRef<'a>,
    collapsed_preview: Option<&'a str>,
    can_collapse: bool,
    suggestion: bool,
    suggest: (bool, &'static str),
    steps: [[Result<(), &'static str>; 2]; 2],
    stale: bool,
    lines: (usize, usize),
    side: &'a str,
    can_save: bool,
    editing: bool,
}
type ReviewNoteViews<'a> =
    &'a std::collections::HashMap<String, (muster_core::review::ReviewNote, AnchorOutcome)>;
type ReviewNotices<'a> = &'a std::collections::HashMap<String, (String, bool)>;
type AnnotationNotes<'a, 'b> = (
    ReviewNoteViews<'a>,
    ReviewNotices<'b>,
    bool,
    Option<&'a str>,
);

fn diff_annotation_element(
    annotation: &DiffAnnotation,
    roles: Roles,
    mono: gpui_kit::Pixels,
    composer: ComposerInputs<'_>,
    notes: AnnotationNotes<'_, '_>,
    context: (&str, &str, &gpui_kit::WeakEntity<TerminalWindow>),
) -> AnyElement {
    let (note_views, notices, include_outdated, current_note) = notes;
    let (checkout_id, id, annotation_weak) = context;
    let annotation_id = annotation.id().to_string();
    if annotation_id == "review-composer" {
        return review_composer_card(composer, annotation_weak, roles);
    }
    if let Some((note, outcome)) = note_views.get(&annotation_id) {
        return review_note_card(
            note,
            *outcome,
            include_outdated,
            current_note == Some(note.id.as_str()),
            annotation_weak,
            checkout_id,
            roles,
        );
    }
    let path = annotation.path().to_string();
    let (message, retry) = notices.get(&path).cloned().unwrap_or_default();
    diff_notice_row(path, message, retry, mono, annotation_weak, id, roles)
}

struct ReviewHeading<'a> {
    title: String,
    checkout: &'a str,
    selected: Option<&'a String>,
    source: Option<(Repo, muster_core::workspace::Checkout, String)>,
}

fn review_title_row(
    heading: ReviewHeading<'_>,
    entities: (
        &gpui_kit::WeakEntity<TerminalWindow>,
        gpui_kit::WeakEntity<TerminalWindow>,
    ),
    roles: Roles,
    review: &crate::review::ReviewState,
    note_count: usize,
    suggest: (bool, &'static str),
) -> AnyElement {
    let ReviewHeading {
        title,
        checkout,
        selected,
        source,
    } = heading;
    let (weak, close) = entities;

    let opencode_selected = review.opencode_selected();
    let has_pending_opencode = !crate::review::can_start_opencode_round(&review.opencode_rounds);
    let (suggest_disabled, suggest_help) = suggest;
    div()
        .id("review-title-row")
        .test_support()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .when_some(selected, |row, path| {
                    row.child(crate::file_icons::element(
                        "review-file-icon",
                        path.rsplit('/').next().unwrap_or(path),
                        false,
                        px(crate::theme::compact::ICON),
                        &roles,
                    ))
                })
                .child({
                    let title = div()
                        .id("review-title")
                        .test_support()
                        .min_w_0()
                        .truncate()
                        .text_size(px(crate::theme::compact::ROW_TEXT_PX))
                        .text_color(roles.text)
                        .resting_tooltip(title.clone())
                        .child(title);
                    if let Some(path) = selected {
                        title
                            .context_menu(crate::inspector::path_menu(
                                checkout,
                                path,
                                source.is_some(),
                                weak,
                            ))
                            .into_any_element()
                    } else {
                        title.into_any_element()
                    }
                })
                // All changes has a copy button per file rather than one on its title.
                .when_some(selected.cloned(), |row, path| {
                    let copied = weak.clone();
                    row.child(
                        Button::new("copy-diff-path")
                            .text()
                            .cursor_default()
                            .small()
                            .compact()
                            .h(px(20.))
                            .flex_none()
                            .icon(IconName::Copy)
                            .accessibility_label(format!("Copy relative path: {path}"))
                            .resting_tooltip("Copy relative path")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    path.clone(),
                                ));
                                let _ = copied.update(cx, |app, cx| {
                                    app.push_info("Path copied to clipboard", cx)
                                });
                            }),
                    )
                }),
        )
        // The action and the destination chooser are one
        // control: two halves of the same button, joined edge
        // to edge and rounded only at the outer corners, so
        // the chooser reads as part of the action rather than
        // as a second thing to press beside it. The inner
        // corners are named here because a split has to say
        // which corners it keeps, and the outer one is the
        // theme's own control radius.
        .child({
            let primary = weak.clone();
            let choose = weak.clone();
            let busy = review.output_busy();
            let unavailable = note_count == 0 || busy;
            let label = if opencode_selected {
                "Send to OpenCode"
            } else {
                "Copy"
            };
            div()
                .id("review-export")
                .test_support()
                .flex()
                .flex_none()
                .child(
                    Button::new("review-primary-action")
                        .primary()
                        .small()
                        .compact()
                        .rounded_l(px(4.))
                        .rounded_r_none()
                        .label(label)
                        .accessibility_label(label)
                        .disabled(unavailable || (opencode_selected && has_pending_opencode))
                        .when(!opencode_selected, |button| {
                            button.resting_tooltip(
                                "Copy review as Markdown. Only included notes are completed.",
                            )
                        })
                        .on_click(move |_, window, cx| {
                            let _ = primary.update(cx, |app, cx| {
                                if opencode_selected {
                                    app.send_review_to_opencode(window, cx);
                                } else {
                                    app.copy_review(window, cx);
                                }
                            });
                        }),
                )
                .child(
                    Button::new("review-destination")
                        .primary()
                        .small()
                        .compact()
                        .rounded_r(px(4.))
                        .rounded_l_none()
                        .dropdown_caret(true)
                        .accessibility_label("Review destination")
                        .disabled(busy)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            let copy = choose.clone();
                            let save = choose.clone();
                            let opencode = choose.clone();
                            let menu = menu
                                .item(
                                    PopupMenuItem::new("Copy review")
                                        .disabled(unavailable)
                                        .on_click(move |_, window, cx| {
                                            let _ = copy.update(cx, |app, cx| {
                                                app.copy_review(window, cx);
                                            });
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new("Save as Markdown file")
                                        .disabled(unavailable)
                                        .on_click(move |_, window, cx| {
                                            let _ = save.update(cx, |app, cx| {
                                                app.export_review(window, cx);
                                            });
                                        }),
                                )
                                .item(PopupMenuItem::new("Send to OpenCode").on_click(
                                    move |_, _, cx| {
                                        let _ = opencode.update(cx, |app, cx| {
                                            app.choose_opencode_destination(cx);
                                        });
                                    },
                                ));
                            if !opencode_selected {
                                return menu;
                            }
                            let markdown = choose.clone();
                            menu.separator().item(
                                PopupMenuItem::new("Make Copy the default").on_click(
                                    move |_, _, cx| {
                                        let _ = markdown.update(cx, |app, cx| {
                                            app.set_destination(
                                                muster_core::opencode::Destination::Markdown,
                                                cx,
                                            );
                                        });
                                    },
                                ),
                            )
                        }),
                )
        })
        .child({
            let suggest = weak.clone();
            Button::new("suggest-review-changes")
                .text()
                .cursor_default()
                .small()
                .compact()
                .label("Suggest changes")
                .accessibility_label("Suggest changes")
                .disabled(suggest_disabled)
                .resting_tooltip(suggest_help)
                .on_click(move |_, window, cx| {
                    let _ = suggest.update(cx, |app, cx| app.suggest_review_changes(window, cx));
                })
        })
        .when_some(source, |header, (repo, source_checkout, path)| {
            let weak = weak.clone();
            header.child(
                Button::new(format!("diff-open-source-{path}"))
                    .text()
                    .cursor_default()
                    .small()
                    .compact()
                    .h(px(24.))
                    .label("Source")
                    .accessibility_label(format!("Show the source of {path}"))
                    .resting_tooltip("Show this file's source")
                    .on_click(move |_, window, cx| {
                        let (repo, checkout, path) =
                            (repo.clone(), source_checkout.clone(), path.clone());
                        let _ = weak.update(cx, |app, cx| {
                            app.request_document(repo, checkout, path, window, cx)
                        });
                    }),
            )
        })
        .child(
            Button::new("close-diff")
                .ghost()
                .small()
                .compact()
                .icon(IconName::X)
                .accessibility_label("Close preview")
                .resting_tooltip("Close preview")
                .on_click(move |_, window, cx| {
                    let _ = close.update(cx, |app, cx| {
                        app.close_diff();
                        app.focus_terminal(window, cx);
                        cx.notify();
                    });
                }),
        )
        .into_any_element()
}

pub(crate) fn review_note_summary(saved: usize, included: usize) -> String {
    format!("{saved} saved · {included} included")
}

fn review_secondary_row(
    weak: &gpui_kit::WeakEntity<TerminalWindow>,
    roles: Roles,
    review: &crate::review::ReviewState,
    summary: Option<AnyElement>,
    details: (Option<AnyElement>, Option<AnyElement>),
    has_outdated: bool,
    exported: Option<String>,
) -> AnyElement {
    let (stats, context) = details;
    let include_outdated = review.include_outdated;
    let destination_busy = review.destination_busy;
    let opencode_loading = review.opencode_loading;
    let opencode_selected = review.opencode_selected();
    let destination_error = opencode_selected
        .then(|| review.destination_error.clone())
        .flatten();
    let opencode_rounds = &review.opencode_rounds;
    let opencode_total = review.opencode_sessions.len();
    let opencode_target_label = match &review.destination {
        Some(muster_core::opencode::Destination::Opencode { session_id }) => review
            .opencode_sessions
            .iter()
            .find(|session| &session.id == session_id)
            .map(|session| session.display_title().to_string())
            .unwrap_or_else(|| "Selected session".into()),
        Some(muster_core::opencode::Destination::OpencodeNew) => "New session".into(),
        _ => String::new(),
    };
    let opencode_search = review.opencode_search.clone();
    let opencode_status = opencode_selected
        .then(|| opencode_rounds.last())
        .flatten()
        .map(|round| {
            format!(
                "Review · {}",
                crate::review::opencode_round_state(round.status)
            )
        });
    let opencode_session = match (&review.destination, opencode_selected) {
        (Some(muster_core::opencode::Destination::Opencode { session_id }), true) => {
            Some(session_id.clone())
        }
        _ => None,
    };
    // Reserve a control's height before the first save adds note navigation.
    // Otherwise the entire diff moves when a draft becomes a saved note.
    div().id("review-secondary-row").test_support()
                            .flex().flex_wrap().items_center().gap_2().min_w_0().min_h(px(20.)).text_size(px(11.))
                            .when_some(stats, |row, stats| row.child(stats))
                            .when_some(context, |row, context| row.child(context))
                            .when_some(summary, |row, summary| row.child(summary))
                            .when(has_outdated, |row| {
                                let toggle = weak.clone();
                                row.child(Checkbox::new("review-outdated")
                                    .checked(include_outdated).label("Include outdated notes")
                                    .on_change(move |_, _, cx| { let _ = toggle.update(cx, |app, cx| app.toggle_include_outdated(cx)); }))
                            })
                            .when_some(exported, |row, path| {
                                let copy = path.clone();
                                let copied = weak.clone();
                                row.child(div().flex().items_center().gap_1().min_w_0()
                                    .child(div().id("review-exported-path").test_support()
                                        // Bounded, and shrinkable below that bound: a home
                                        // directory is longer than this row is wide, and a
                                        // path that pushes the rest of the row off the pane
                                        // is a path nobody could read. The icon beside it
                                        // never shrinks, so the path is what gives way.
                                        .max_w(px(320.)).min_w_0().truncate()
                                        .child(path.clone()))
                                    // Legacy's document toolbar: the path, and the icon that
                                    // puts it on the clipboard beside it.
                                    .child(Button::new("copy-review-export-path")
                                        // A text button draws no box of its own: the
                                        // toolkit's size ladder reaches the button
                                        // variants that fill one, and not this one.
                                        // The height is the target this control
                                        // offers, so it is named here.
                                        .text().cursor_default().small().compact().h(px(20.))
                                        .icon(IconName::Copy)
                                        .accessibility_label("Copy the saved review's path")
                                        .resting_tooltip(path.clone())
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy.clone()));
                                            let _ = copied.update(cx, |app, cx| app.push_info("Path copied to clipboard", cx));
                                        })))
                            })
                            .when(opencode_selected, |row| {
                                let choose = weak.clone();
                                // The search comes first: it is what narrows the
                                // list the chooser below offers. It is only here
                                // when the list is long enough to need one.
                                let searched = row
                                    .when(opencode_total > crate::agent_watch::SEARCH_THRESHOLD, |row| {
                                        row.when_some(opencode_search.clone(), |row, search| {
                                            row.child(
                                                gpui_kit::component::input::Input::new(&search)
                                                    .id("review-opencode-search")
                                                    .small()
                                                    .bg(roles.surface_base)
                                                    .aria_label("Search OpenCode sessions")
                                                    .w(px(150.)),
                                            )
                                        })
                                    });
                                searched.child(
                                    Button::new("review-opencode-session")
                                        .xsmall()
                                        .label(opencode_target_label.clone())
                                        .accessibility_label("OpenCode session")
                                        .resting_tooltip(opencode_target_label.clone())
                                        .dropdown_caret(true)
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, _, cx| {
                                                let mut menu = menu.min_w(px(260.));
                                                // Filter the latest sessions only when this menu opens,
                                                // never during ordinary diff repaints.
                                                let Some(view) = choose.upgrade() else {
                                                    return menu;
                                                };
                                                for session in view.read(cx).opencode_session_choices() {
                                                    let id = session.id.clone();
                                                    let title =
                                                        session.display_title().to_string();
                                                    let weak = choose.clone();
                                                    menu = menu.item(
                                                        PopupMenuItem::new(title).on_click(
                                                            move |_, _, cx| {
                                                                let _ = weak.update(
                                                                    cx,
                                                                    |app, cx| {
                                                                        app.choose_opencode_session(
                                                                            Some(id.clone()),
                                                                            cx,
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                        ),
                                                    );
                                                }
                                                let weak = choose.clone();
                                                menu.item(
                                                    PopupMenuItem::new("New session").on_click(
                                                        move |_, _, cx| {
                                                            let _ = weak.update(cx, |app, cx| {
                                                                app.choose_opencode_session(
                                                                    None, cx,
                                                                );
                                                            });
                                                        },
                                                    ),
                                                )
                                            },
                                        ),
                                )
                            })
                            .when_some(opencode_session, |row, session| row.child(Button::new("copy-opencode-session-id")
                                .text().cursor_default().small().compact().h(px(20.)).label("Copy session ID").resting_tooltip(session.clone())
                                .accessibility_label("Copy the app-created OpenCode session id")
                                .on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(session.clone())))))
                            .when_some(opencode_status, |row, status| row.child(div().id("opencode-review-status").test_support()
                                .text_size(px(11.)).text_color(roles.text_muted).child(status)))
                            .when_some(destination_error, |row, error| row.child(div().id("opencode-review-error").test_support()
                                .text_size(px(11.)).text_color(roles.status.danger_text).child(error)))
                            .when_some(opencode_rounds.iter().find(|round| opencode_selected && (round.status.is_pending()
                                || round.status == muster_core::opencode::RoundStatus::Unknown))
                                .map(|round| (round.id.clone(), round.status)), |row, (round_id, status)| {
                                    let reconcile = weak.clone();
                                    let reconcile_id = round_id.clone();
                                    let weak = weak.clone();
                                    let button = Button::new("resolve-opencode-round").small().compact();
                                    let button = match status {
                                        muster_core::opencode::RoundStatus::Queued => button.label("Retry queued review").on_click(move |_, window, cx| {
                                            let _ = weak.update(cx, |app, cx| app.retry_queued_opencode_rounds(window, cx));
                                        }),
                                        muster_core::opencode::RoundStatus::Unknown => button.label("Allow retry (may duplicate)")
                                            .resting_tooltip("This review may already have been delivered. Sending it again may deliver it twice.")
                                            .on_click(move |_, window, cx| {
                                                let round_id = round_id.clone();
                                                let _ = weak.update(cx, |app, cx| app.resend_unknown_opencode_round(&round_id, window, cx));
                                            }),
                                        _ => {
                                            let round_id = round_id.clone();
                                            button.label("Reconcile uncertain send").on_click(move |_, window, cx| {
                                                let _ = weak.update(cx, |app, cx| app.reconcile_opencode_round(&round_id, window, cx));
                                            })
                                        }
                                    };
                                    row.child(button.disabled(destination_busy || opencode_loading))
                                        .when(status == muster_core::opencode::RoundStatus::Unknown, |row| row.child(
                                            Button::new("recheck-unknown-opencode-round").small().compact().label("Check delivery again")
                                                .disabled(destination_busy || opencode_loading)
                                                .on_click(move |_, window, cx| {
                                                    let _ = reconcile.update(cx, |app, cx| app.reconcile_opencode_round(&reconcile_id, window, cx));
                                                })))
                                })
        .into_any_element()
}

impl DiffPane {
    /// A file in the change set is closed again, which forgets its diff and the
    /// queue slot that was reading it.
    pub(crate) fn collapse_diff_file(
        &mut self,
        files: &mut FilesPanel,
        checkout: &str,
        path: &str,
    ) {
        let key = (checkout.to_owned(), path.to_owned());
        self.expanded_diffs.remove(&key);
        files.diff_queue.forget(&key);
        files.git_diff_request.remove(&key);
        files.git_diff.remove(&key);
        files.git_diff_errors.remove(&key);
    }

    pub(crate) fn prune_diff_cache(&self, files: &mut FilesPanel) {
        let owner = self.open_diff.as_ref();
        let expanded = &self.expanded_diffs;
        let wanted = |key: &(String, String)| {
            owner.is_some_and(|(checkout, path)| {
                &key.0 == checkout
                    && match path {
                        Some(path) => &key.1 == path,
                        None => expanded.contains(key),
                    }
            })
        };
        files.git_diff.retain(|key, _| wanted(key));
        files.git_diff_request.retain(|key, _| wanted(key));
        files.git_diff_errors.retain(|key, _| wanted(key));
    }

    /// The delimited file whose diff can be read as a table: its checkout, its
    /// path, and the two sources the change set carries for it.
    ///
    /// A diff holds the whole text of both sides, which is what a table needs
    /// and a patch does not: a patch is the lines that changed, and a table is
    /// the records that did not change as much as the ones that did.
    fn table_diff_target(
        &self,
        files: &FilesPanel,
    ) -> Option<(String, String, [std::sync::Arc<str>; 2])> {
        let (checkout, selected) = self.open_diff.clone()?;
        let path = selected?;
        if !crate::document::is_delimited(&path) {
            return None;
        }
        let diff = files.git_diff.get(&(checkout.clone(), path.clone()))?;
        if diff.is_binary || diff.too_large {
            return None;
        }
        let sources = diff.syntax_sources.clone()?;
        Some((checkout, path, sources))
    }
}

impl TerminalWindow {
    /// Open the worktree a sidebar row names.
    ///
    /// One action for the row and for the button drawn over its label, because
    /// they are the same click on different pixels: a row is one target with a
    /// focus ring, a tooltip and a count in it, not two targets that happen to
    /// agree. Whether the checkout has changes is Git's answer and not the row's
    /// `+N -N`, which a binary change writes as `+0 -0`; a checkout with a change
    /// set opens it, a known-clean one shows its terminal, and clicking a terminal
    /// always shows that terminal. When Git has not answered yet, neither answer
    /// is available, and the click waits for that read rather than claiming a
    /// checkout is clean because nothing has been counted.
    pub(crate) fn select_checkout_row(
        &mut self,
        checkout: &str,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let checkout = checkout.to_owned();
        self.request_document_transition(
            Box::new(move |app, window, cx| app.select_checkout_row_now(&checkout, window, cx)),
            window,
            cx,
        );
    }

    fn select_checkout_row_now(
        &mut self,
        checkout: &str,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.navigation.select_checkout(checkout) {
            return;
        }
        self.clear_document(cx);
        self.diff_pane.open_diff = None;
        self.persist();
        self.refresh_diff_totals(cx);
        match self.change_presence(checkout) {
            ChangePresence::Present => {
                self.files_panel.inspector_tab = InspectorTab::Changes;
                self.open_changes(checkout, None, cx);
            }
            ChangePresence::Absent => self.focus_terminal(window, cx),
            // Asking for the status the row decision needs is the coalesced,
            // background read the Changes tab already asks for, so a click on a
            // checkout nobody has read yet costs Git a read and not a process per
            // row.
            ChangePresence::Unknown | ChangePresence::Failed => {
                self.diff_pane.pending_row_choice = Some(RowChoice {
                    checkout: checkout.to_owned(),
                    intent: self.view_intent,
                });
                self.request_git_status(checkout, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn request_open_changes(
        &mut self,
        checkout: &str,
        path: Option<String>,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.request_diff_destination(checkout, path, None, ViewOpen::Keep, window, cx);
    }

    pub(crate) fn close_diff(&mut self) {
        if let Some((checkout_id, path)) = self.diff_pane.open_diff.take() {
            self.forget_view(&ViewPin {
                checkout_id,
                path,
                kind: ViewKind::Diff,
            });
        }
        self.diff_pane.diff_view = None;
        self.diff_pane.note_target = None;
        self.diff_pane.pending_note = None;
        self.diff_pane.prune_diff_cache(&mut self.files_panel);
    }

    pub(crate) fn request_note(
        &mut self,
        checkout: &str,
        id: &str,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        // The inspector also lists outdated notes excluded from delivery.
        let Some(path) = self
            .review
            .notes
            .get(checkout)
            .into_iter()
            .flatten()
            .find(|note| note.id == id)
            .map(|note| note.path.clone())
        else {
            return;
        };
        self.request_diff_destination(
            checkout,
            Some(path),
            Some(id.to_owned()),
            ViewOpen::Keep,
            window,
            cx,
        );
    }

    pub(crate) fn request_diff_destination(
        &mut self,
        checkout: &str,
        path: Option<String>,
        note: Option<String>,
        mode: ViewOpen,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if note.is_none()
            && let Some(file) = path.as_deref()
            && self
                .diff_pane
                .open_diff
                .as_ref()
                .is_some_and(|(id, p)| id == checkout && *p == path)
        {
            if mode == ViewOpen::Keep {
                self.navigation.keep_view(checkout, ViewKind::Diff, file);
            }
            self.diff_pane.note_target = None;
            self.diff_pane.pending_note = None;
            cx.notify();
            return;
        }
        let checkout = checkout.to_owned();
        // The search over the sessions a review can go to is opened with the change
        // set: it is part of the panel that is about to be on screen.
        self.open_opencode_search(window, cx);
        self.request_document_transition(
            Box::new(move |app, _, cx| {
                if app.navigation.active_checkout.as_deref() != Some(&checkout) {
                    if !app.navigation.select_checkout(&checkout) {
                        return;
                    }
                    app.persist();
                }
                app.open_changes_with(&checkout, path, mode, cx);
                if let Some(id) = note {
                    app.diff_pane.diff_table_preview = None;
                    app.diff_pane.note_target = Some(id.clone());
                    app.diff_pane.pending_note = Some(id);
                }
            }),
            window,
            cx,
        );
    }

    pub(crate) fn open_changes(
        &mut self,
        checkout: &str,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_changes_with(checkout, path, ViewOpen::Keep, cx);
    }

    fn open_changes_with(
        &mut self,
        checkout: &str,
        path: Option<String>,
        mode: ViewOpen,
        cx: &mut Context<Self>,
    ) {
        self.clear_document(cx);
        self.diff_pane.open_diff = Some((checkout.to_owned(), path.clone()));
        self.register_view(
            ViewPin {
                checkout_id: checkout.to_owned(),
                kind: ViewKind::Diff,
                path: path.clone(),
            },
            mode,
        );
        // A choice raised about one change set is not a choice about another.
        self.review.opencode_choice = None;
        self.restore_opencode_review(checkout, cx);
        self.sync_opencode_sessions(cx);
        self.diff_pane.prune_diff_cache(&mut self.files_panel);
        self.frame.focus_pending = false;
        self.interaction.open_crumb = None;
        if let Some(path) = path {
            self.request_file_diff(checkout, &path, cx);
        } else {
            self.request_git_status(checkout, cx);
            if let Some(path) = self.review.composer.as_ref().and_then(|composer| {
                (composer.checkout_id == checkout).then(|| composer.path.clone())
            }) {
                self.expand_diff_file(checkout, &path, cx);
            }
        }
        cx.notify();
    }

    /// A file in the change set is opened: ask Git for its diff and remember
    /// that it is open.
    ///
    /// The diff's own chevron and a click anywhere on the file's header row are
    /// the same gesture on different pixels, so they share this rather than
    /// keeping one state transition each. A single file's diff is already read
    /// before it is drawn, so this is the change set's path.
    pub(crate) fn expand_diff_file(&mut self, checkout: &str, path: &str, cx: &mut Context<Self>) {
        self.diff_pane
            .expanded_diffs
            .insert((checkout.to_owned(), path.to_owned()));
        self.request_file_diff(checkout, path, cx);
    }

    /// The centre pane's change set, as a patch or — for a delimited file — as
    /// the table it is.
    ///
    /// The patch is what the pane has always drawn. A `.csv` gets the other
    /// reading beside it, the way a Markdown document does: the same change set
    /// measured cell by cell instead of line by line, with the strip above it
    /// naming the file and offering the other view.
    pub(crate) fn diff_element(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = self.diff_pane.table_diff_target(&self.files_panel);
        let showing = match (&self.diff_pane.diff_table_preview, &target) {
            (Some(current), Some((_, path, _))) => current == path,
            _ => false,
        };
        if showing {
            let (checkout, path, sources) = target?;
            return Some(self.table_diff_element(&checkout, &path, &sources, window, cx));
        }
        let patch = self.diff_patch_element(window, cx)?;
        let Some((_, path, _)) = target else {
            return Some(patch);
        };
        Some(
            div()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.table_toggle_strip(&path, false, cx))
                .child(div().flex_1().min_h_0().child(patch))
                .into_any_element(),
        )
    }

    /// The strip above a delimited file's diff: the file it is, and the button
    /// that offers the other reading of it.
    fn table_toggle_strip(
        &self,
        path: &str,
        showing_table: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let path = path.to_owned();
        let (label, accessibility, tooltip) = if showing_table {
            ("Patch", "Read this change as its patch", "Read the patch")
        } else {
            ("Table", "Read this change as its table", "Read the table")
        };
        div()
            .id("diff-table-strip")
            .test_support()
            .when(!showing_table, |strip| {
                strip.bg(self
                    .frame
                    .material
                    .work_surface(roles.content, self.frame.appearance.diff_opacity))
            })
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .p(px(2.))
            .border_b_1()
            .border_color(roles.border)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(DIFF_CHROME_PX))
                    .text_color(roles.text_muted)
                    .child(path.clone()),
            )
            .child(
                Button::new("diff-toggle-table")
                    .text()
                    .cursor_default()
                    .small()
                    .compact()
                    .label(label)
                    .accessibility_label(accessibility)
                    .resting_tooltip(tooltip)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.diff_pane.diff_table_preview = if showing_table {
                            None
                        } else {
                            Some(path.clone())
                        };
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// A delimited file's change drawn as a table: the records of the new side,
    /// each against the record it stands in for, with the cells that differ
    /// marked on it.
    fn table_diff_element(
        &mut self,
        checkout: &str,
        path: &str,
        sources: &[std::sync::Arc<str>; 2],
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let revision = self
            .files_panel
            .git_diff
            .get(&(checkout.to_owned(), path.to_owned()))
            .map(|diff| diff.revision.clone())
            .unwrap_or_default();
        let key = format!("{checkout}\0{path}\0{revision}");
        if self.diff_pane.diff_table_key != key || self.diff_pane.diff_table_comparison.is_none() {
            let hint = csv::Delimiter::from_extension(
                path.rsplit(['/', '\\'])
                    .next()
                    .and_then(|name| name.rsplit_once('.'))
                    .map(|(_, extension)| extension)
                    .unwrap_or_default(),
            );
            let old = csv::parse(&sources[0], hint, csv::MAX_DIFF_ROWS);
            let new = csv::parse(&sources[1], hint, csv::MAX_DIFF_ROWS);
            let columns = if new.columns.is_empty() {
                old.columns.clone()
            } else {
                new.columns.clone()
            };
            self.diff_pane.diff_table_comparison =
                Some((columns, std::sync::Arc::new(csv::diff(&old, &new))));
            self.diff_pane.diff_table_key = key;
            self.diff_pane.diff_table_grid = Grid::new();
        }
        let Some((columns, compared)) = &self.diff_pane.diff_table_comparison else {
            return div().into_any_element();
        };

        let mut notice = compared.truncated.then(|| {
            format!(
                "Compared the first {rows} records of each side. Read the patch for the whole change.",
                rows = csv::MAX_DIFF_ROWS
            )
        });
        if compared.columns_changed && notice.is_none() {
            notice = Some(
                "The columns were renamed or reordered; the rows are read as they now stand."
                    .into(),
            );
        }
        div()
            .id("diff-table")
            .test_support()
            .bg(Roles::of(cx).surface_base)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.table_toggle_strip(path, true, cx))
            .child(div().flex_1().min_h_0().child(grid_element(
                GridMode::Diff,
                &self.diff_pane.diff_table_grid,
                columns,
                &compared.rows,
                notice,
                window,
                cx,
            )))
            .into_any_element()
    }

    fn diff_empty_change_set_element(&self, checkout: &str, cx: &mut Context<Self>) -> AnyElement {
        let message = self
            .files_panel
            .git_status_errors
            .get(checkout)
            .cloned()
            .unwrap_or_else(|| {
                if self.files_panel.git_status.contains_key(checkout) {
                    "No changed files.".into()
                } else {
                    "Loading changes…".into()
                }
            });
        let mut empty = div().p_3().child(message);
        if self.files_panel.git_status_errors.contains_key(checkout) {
            let weak = cx.weak_entity();
            let checkout = checkout.to_owned();
            empty = empty.child(
                Button::new("retry-change-set")
                    .small()
                    .label("Retry")
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |app, cx| app.request_git_status(&checkout, cx));
                    }),
            );
        }
        empty.into_any_element()
    }

    fn diff_notices(
        &self,
        owner: &(String, Option<String>),
        paths: &[String],
    ) -> std::collections::HashMap<String, (String, bool)> {
        let (checkout, selected) = owner;
        let mut notices = std::collections::HashMap::new();
        for path in paths {
            let key = (checkout.clone(), path.clone());
            if selected.is_none() && !self.diff_pane.expanded_diffs.contains(&key) {
                continue;
            }
            let (message, retry) = if let Some(error) = self.files_panel.git_diff_errors.get(&key) {
                (Some(error.clone()), true)
            } else if let Some(diff) = self.files_panel.git_diff.get(&key) {
                let message = if diff.too_large {
                    Some("Diff exceeds safe preview limits (16 MiB, 100,000 rows, 10,000 hunks or 64 KiB per line).".into())
                } else if let Some(target) = &diff.symlink_target {
                    Some(format!("Symlink target: {target}"))
                } else if diff.is_binary {
                    Some(binary_notice(
                        diff.image,
                        &self.git_status_status(checkout, path),
                    ))
                } else if diff.patch.is_empty() {
                    Some(match self.effective_origin(checkout) {
                        DiffOrigin::DefaultBranch => {
                            "No net text changes against the default branch.".to_owned()
                        }
                        DiffOrigin::Branch(name) => format!("No net text changes against {name}."),
                        DiffOrigin::WorkingTree => {
                            "No uncommitted changes in this file.".to_owned()
                        }
                        DiffOrigin::Staged => "No staged changes in this file.".to_owned(),
                    })
                } else {
                    None
                };
                (message, false)
            } else if self.files_panel.git_diff_request.contains_key(&key) {
                (Some("Loading diff…".into()), false)
            } else {
                (
                    Some("The diff queue is full. Close an expanded file, then try again.".into()),
                    true,
                )
            };
            if let Some(message) = message {
                notices.insert(path.clone(), (message, retry));
            }
        }
        notices
    }

    fn sync_diff_view(
        &mut self,
        owner: &(String, Option<String>),
        paths: &[String],
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> Option<DiffLinePosition> {
        let (checkout, selected) = owner;
        let revisions = paths
            .iter()
            .map(|path| {
                let key = (checkout.clone(), path.clone());
                let revision = if let Some(diff) = self.files_panel.git_diff.get(&key) {
                    diff.revision.clone()
                } else if let Some(error) = self.files_panel.git_diff_errors.get(&key) {
                    format!("error:{error}")
                } else if self.files_panel.git_diff_request.contains_key(&key) {
                    "loading".into()
                } else {
                    "unloaded".into()
                };
                (path.clone(), revision)
            })
            .collect::<Vec<_>>();
        // A return starts a new Git read. Do not consume the old state on
        // the temporary empty/placeholder frame before that read settles.
        let returning = self.diff_pane.parked.iter().position(|p| p.owner == *owner);
        let ready_to_restore = returning.is_some()
            && !paths.is_empty()
            && paths.iter().all(|path| {
                let key = (checkout.clone(), path.clone());
                (selected.is_none() && !self.diff_pane.expanded_diffs.contains(&key))
                    || self.files_panel.git_diff.contains_key(&key)
                    || self.files_panel.git_diff_errors.contains_key(&key)
            });
        let mut bookmark = None;
        let mut restored_selection = None;
        if let Some(index) = returning.filter(|_| ready_to_restore) {
            let mut parked = self.diff_pane.parked.remove(index);
            if let Some(mut view) = parked
                .viewer
                .take()
                .filter(|view| view.revisions == revisions)
            {
                view.comment_keys = Some(comment_lane::keys(window, cx));
                // A user may have focused a palette or menu during the read.
                let restore_focus = self.diff_pane.diff_view.as_ref().is_none_or(|loading| {
                    loading.state.read(cx).focus_handle(cx).is_focused(window)
                });
                if restore_focus {
                    view.state.read(cx).focus_handle(cx).focus(window, cx);
                }
                view.resume_composer = restore_focus
                    && self.review.composer.as_ref().is_some_and(|draft| {
                        !draft.collapsed
                            && draft.checkout_id == *checkout
                            && paths.contains(&draft.path)
                    });
                self.diff_pane.diff_view = Some(view);
            } else {
                bookmark = parked.top;
            }
            if let Some((range, revision)) = parked.selection
                && revisions
                    .iter()
                    .any(|(path, rev)| path == range.path().as_str() && rev == &revision)
            {
                restored_selection = Some(range);
            }
        }
        let rebuild = self
            .diff_pane
            .diff_view
            .as_ref()
            .is_none_or(|view| view.owner != *owner || view.revisions != revisions);
        if rebuild {
            let source_bytes = paths
                .iter()
                .filter_map(|path| {
                    self.files_panel
                        .git_diff
                        .get(&(checkout.clone(), path.clone()))
                })
                .map(|diff| {
                    diff.patch.len()
                        + diff
                            .syntax_sources
                            .as_ref()
                            .map_or(0, |s| s[0].len() + s[1].len())
                })
                .sum();
            let mut files = Vec::with_capacity(paths.len());
            let mut lane_rows = Vec::with_capacity(paths.len());
            let mut parse_errors = std::collections::HashMap::new();
            let mut ready = std::collections::HashSet::new();
            // A checkout refresh often changes just one file. Reuse only a
            // ready, unchanged slot of this exact viewer. DiffFile shares its
            // parsed representation; placeholders and errors are not cached.
            let previous = self
                .diff_pane
                .diff_view
                .as_ref()
                .filter(|view| view.owner == *owner);
            for (index, slot @ (path, _)) in revisions.iter().enumerate() {
                if let Some(view) = previous
                    && view.revisions.get(index) == Some(slot)
                    && view.ready.contains(path)
                    && let Some(file) = view.state.read(cx).files().get(index)
                {
                    ready.insert(path.clone());
                    lane_rows.push(view.lane_rows[index].clone());
                    files.push(file.clone());
                    continue;
                }
                let diff = self
                    .files_panel
                    .git_diff
                    .get(&(checkout.clone(), path.clone()));
                let parsed = diff
                    .filter(|diff| !diff.patch.is_empty() && !diff.too_large && !diff.is_binary)
                    .map(|diff| DiffFile::parse(&diff.patch));
                let file = match parsed {
                    Some(Ok(mut parsed)) if parsed.len() == 1 && !parsed[0].is_truncated() => {
                        ready.insert(path.clone());
                        parsed.remove(0)
                    }
                    Some(Err(error)) => {
                        parse_errors.insert(path.clone(), format!("Cannot parse diff: {error}"));
                        placeholder(path)
                    }
                    Some(Ok(_)) => {
                        parse_errors.insert(
                            path.clone(),
                            "Cannot parse diff: unrecognized patch format.".into(),
                        );
                        placeholder(path)
                    }
                    None => placeholder(path),
                };
                // Keep comment handles on Git's actual hunks. Additional
                // context is readable and selectable, not a new review anchor.
                let mut rows = comment_lane::MarkerRows::new(&file);
                let mut file = file;
                if ready.contains(path)
                    && let Some(patch) = diff.and_then(|diff| diff.context_patch())
                    && let Ok(mut parsed) = DiffFile::parse(&patch)
                    && parsed.len() == 1
                    && !parsed[0].is_truncated()
                    && parsed[0].path() == file.path()
                {
                    rows.has_context = true;
                    file = parsed.remove(0);
                }
                let mut file = file.with_language(crate::document::syntax_language(path));
                if let Some(sources) = diff.and_then(|diff| diff.syntax_sources.as_ref()) {
                    file = file
                        .with_syntax_source(DiffSide::Original, sources[0].clone())
                        .with_syntax_source(DiffSide::Modified, sources[1].clone());
                }
                lane_rows.push(rows);
                files.push(file);
            }
            let has_context = lane_rows.iter().any(|rows| rows.has_context);
            let ready = std::rc::Rc::new(ready);
            if let Some(view) = self
                .diff_pane
                .diff_view
                .as_mut()
                .filter(|view| view.owner == *owner)
            {
                view.state.update(cx, |state, cx| {
                    let selection = state.selected_lines().filter(|range| {
                        view.revisions
                            .iter()
                            .find(|(path, _)| path == range.path().as_str())
                            == revisions
                                .iter()
                                .find(|(path, _)| path == range.path().as_str())
                    });
                    state.set_files(files, cx);
                    // Preserve the reader's line selection on unchanged files.
                    if let Some(range) = selection {
                        state.set_selected_lines(Some(range), cx);
                    }
                });
                // A different file can finish loading during a range drag.
                view.source_bytes = source_bytes;
                view.revisions = revisions;
                view.parse_errors = parse_errors;
                view.ready = ready;
                view.lane_rows = lane_rows;
                view.has_context = has_context;
            } else {
                let state = cx.new(|cx| {
                    DiffState::new(files, cx)
                        .with_expansion_lines(20)
                        .with_min_collapsed_lines(1)
                });
                state.read(cx).focus_handle(cx).focus(window, cx);
                let id = checkout.clone();
                let all = selected.is_none();
                let events = cx.subscribe(&state, move |app, source, event: &DiffEvent, cx| {
                    if app
                        .diff_pane
                        .diff_view
                        .as_ref()
                        .is_none_or(|view| view.state != source)
                    {
                        return;
                    }
                    // Wheel scroll updates the list before the window supplies
                    // the next band of comment controls.
                    match event {
                        DiffEvent::Scrolled => {}
                        DiffEvent::FileExpanded(path) if all => app.expand_diff_file(&id, path, cx),
                        DiffEvent::FileCollapsed(path) if all => {
                            app.diff_pane
                                .collapse_diff_file(&mut app.files_panel, &id, path);
                        }
                        _ if all => {}
                        _ => return,
                    }
                    cx.notify();
                });
                let resume_composer = self.review.composer.as_ref().is_some_and(|composer| {
                    composer.checkout_id == *checkout
                        && selected.as_ref().is_none_or(|path| path == &composer.path)
                });
                let comment_keys = comment_lane::keys(window, cx);
                self.diff_pane.diff_view = Some(DiffView {
                    owner: owner.clone(),
                    revisions,
                    state,
                    parse_errors,
                    ready,
                    lane_rows,
                    has_context,
                    header_stats: DiffStats::default(),
                    drag: None,
                    geometry: Default::default(),
                    resume_composer,
                    note_cursor: None,
                    _events: events,
                    comment_keys: Some(comment_keys),
                    source_bytes,
                });
            }
        }
        if let Some(view) = self.diff_pane.diff_view.as_mut() {
            if let Some(range) = restored_selection {
                view.state
                    .update(cx, |state, cx| state.set_selected_lines(Some(range), cx));
            }
            if self.diff_pane.pending_note.is_some() {
                view.resume_composer = false;
            }
            if view.resume_composer {
                return None;
            }
        }
        bookmark
    }

    fn review_annotations(
        &mut self,
        checkout: &str,
        paths: &[String],
        ready_paths: &std::collections::HashSet<String>,
        annotations: &mut Vec<DiffAnnotation>,
    ) -> std::collections::HashMap<String, (muster_core::review::ReviewNote, AnchorOutcome)> {
        let notes_for_checkout = self
            .review
            .notes
            .get(checkout)
            .into_iter()
            .flatten()
            .filter(|note| paths.contains(&note.path))
            .cloned()
            .collect::<Vec<_>>();
        self.review
            .anchor_hashes
            .retain(|(cached_checkout, path), _| {
                cached_checkout == checkout && paths.contains(path)
            });
        let mut note_lines = std::collections::HashMap::new();
        let mut complete_diffs = std::collections::HashMap::new();
        for note in &notes_for_checkout {
            if complete_diffs.contains_key(&note.path) {
                continue;
            }
            let key = (checkout.to_owned(), note.path.clone());
            if !ready_paths.contains(&note.path) {
                self.review.anchor_hashes.remove(&key);
                complete_diffs.insert(note.path.clone(), false);
                continue;
            }
            let Some(diff) = self.files_panel.git_diff.get(&key) else {
                self.review.anchor_hashes.remove(&key);
                complete_diffs.insert(note.path.clone(), false);
                continue;
            };
            let complete = !diff.too_large && !diff.is_binary && diff.symlink_target.is_none();
            complete_diffs.insert(note.path.clone(), complete);
            note_lines.insert(
                note.path.clone(),
                crate::review::cached_anchor_hashes(
                    &mut self.review,
                    checkout,
                    &note.path,
                    &diff.revision,
                    &diff.patch,
                    &notes_for_checkout,
                ),
            );
        }
        let mut note_views = std::collections::HashMap::with_capacity(notes_for_checkout.len());
        let Some(notes) = self.review.notes.get_mut(checkout) else {
            return note_views;
        };
        for note in notes {
            let Some(&complete) = complete_diffs.get(&note.path) else {
                continue;
            };
            let position = review_position(note);
            let outcome = review::anchor_outcome_hash(
                note,
                note_lines
                    .get(&note.path)
                    .and_then(|hashes| hashes.get(&(note.side, note.line_start)))
                    .and_then(Option::as_deref),
                complete,
            );
            if outcome == AnchorOutcome::Changed {
                note.outdated = true;
            }
            // Keep the saved version in review output, but show only its editor in the diff.
            if self.review.composer.as_ref().is_some_and(|draft| {
                draft.checkout_id == checkout && draft.editing_id.as_ref() == Some(&note.id)
            }) {
                continue;
            }
            let annotation_id = format!("review-note-{}", note.id);
            if matches!(outcome, AnchorOutcome::Missing | AnchorOutcome::Unknown) {
                // A line annotation has no row to attach to when an anchor has disappeared.
                // Keep its controls reachable at file scope instead of silently losing the note.
                annotations.push(DiffAnnotation::file(
                    annotation_id.clone(),
                    note.path.clone(),
                ));
            } else {
                annotations.push(DiffAnnotation::line(annotation_id.clone(), position));
            }
            note_views.insert(annotation_id, (note.clone(), outcome));
        }
        note_views
    }

    /// Cycle through loaded notes without changing the diff owner or draft.
    fn step_review_note(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(view) = self.diff_pane.diff_view.as_mut() else {
            return;
        };
        let (checkout, _) = &view.owner;
        if self.diff_pane.open_diff.as_ref() != Some(&view.owner)
            || self.navigation.active_checkout.as_ref() != Some(checkout)
            || self.review.composer.is_some()
        {
            return;
        }
        let Some(notes) = self.review.notes.get(checkout) else {
            return;
        };
        let candidates = notes
            .iter()
            .filter(|note| view.ready.contains(&note.path))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return;
        }
        let cursor = view
            .note_cursor
            .as_ref()
            .and_then(|id| candidates.iter().position(|note| note.id == *id));
        let index = match (cursor, forward) {
            (None, true) => 0,
            (Some(i), true) => (i + 1) % candidates.len(),
            (None | Some(0), false) => candidates.len() - 1,
            (Some(i), false) => i - 1,
        };
        let note = candidates[index];
        view.note_cursor = Some(note.id.clone());
        let anchor = view.review_anchor(note, cx);
        view.state.update(cx, |state, cx| {
            if let Some(anchor) = anchor {
                state.scroll_to_line(anchor, cx);
            } else {
                state.scroll_to_file(&note.path, cx);
            }
        });
        cx.notify();
    }

    /// Use only the snapshot for the comparison on screen. Sidebar totals
    /// can describe another origin. Missing is not zero.
    fn review_change_stats(
        &self,
        checkout: &str,
        selected: Option<&str>,
        roles: Roles,
    ) -> Option<AnyElement> {
        // Individual patches can finish loading before the change list.
        // Preview the lines without reporting counts from a stale status.
        let Some(status) = self
            .files_panel
            .git_status
            .get(checkout)
            .filter(|_| !self.files_panel.git_status_errors.contains_key(checkout))
        else {
            return self.comment_drag_status(roles);
        };
        let files = &status.files;
        let mut count = 0usize;
        let (mut added, mut removed) = (Some(0u64), Some(0u64));
        for file in files
            .iter()
            .filter(|file| selected.is_none_or(|path| path == file.path))
        {
            count += 1;
            added = added.and_then(|total| total.checked_add(file.additions?));
            removed = removed.and_then(|total| total.checked_add(file.deletions?));
        }
        if count == 0 {
            return self.comment_drag_status(roles);
        }
        let files = if count == 1 {
            "1 file".to_owned()
        } else {
            format!("{count} files")
        };
        let preview = self.comment_drag_status(roles);
        // Retain the measured width of the counters even when showing a
        // preview. A wrapping toolbar would move the line under the pointer.
        let stats = div()
            .id("review-change-stats")
            .test_support()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_color(roles.text_muted)
            .child(files)
            .when_some(added, |row, n| {
                row.child(
                    div()
                        .id("review-additions")
                        .test_support()
                        .aria_label(format!("{n} additions"))
                        .text_color(roles.status.success)
                        .child(format!("+{n}")),
                )
            })
            .when_some(removed, |row, n| {
                row.child(
                    div()
                        .id("review-deletions")
                        .test_support()
                        .aria_label(format!("{n} deletions"))
                        .text_color(roles.status.danger_text)
                        .child(format!("−{n}")),
                )
            });
        Some(
            div()
                .relative()
                .min_w(px(96.))
                .min_h(px(18.))
                .child(stats.when(preview.is_some(), |stats| stats.opacity(0.)))
                .when_some(preview, |row, preview| {
                    row.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .child(preview),
                    )
                })
                .into_any_element(),
        )
    }

    fn context_controls(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let view = self
            .diff_pane
            .diff_view
            .as_ref()
            .filter(|view| view.has_context)?;
        let state = view.state.clone();
        let compact = state.read(cx).context_lines().is_some();
        let weak = cx.weak_entity();
        Some(
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(
                    [
                        (
                            "diff-expand-context",
                            IconName::ChevronsUpDown,
                            "Show all unchanged lines",
                            true,
                        ),
                        (
                            "diff-collapse-context",
                            IconName::Minimize2,
                            "Collapse unchanged lines",
                            false,
                        ),
                    ]
                    .map(|(id, icon, help, expand)| {
                        let weak = weak.clone();
                        let state = state.clone();
                        Button::new(id)
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(icon)
                            .accessibility_label(help)
                            .resting_tooltip(help)
                            .disabled(expand && !compact)
                            .on_click(move |_, _, cx| {
                                state.update(cx, |state, cx| {
                                    if expand {
                                        state.set_context_lines(None, cx);
                                    } else if state.context_lines().is_none() {
                                        state.set_context_lines(Some(3), cx);
                                    } else {
                                        state.collapse_unchanged(cx);
                                    }
                                });
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            })
                    }),
                )
                .into_any_element(),
        )
    }

    fn review_toolbar_element(
        &self,
        owner: &(String, Option<String>),
        suggest_disabled: bool,
        suggest_help: &'static str,
        roles: Roles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (checkout, selected) = owner;
        // What the change set is compared, in the words the title bar says it too.
        let title = selected
            .clone()
            .unwrap_or_else(|| self.diff_comparison_label(checkout));
        // The source of the file whose change is on screen, when there is one to
        // read. A whole change set names no file, so it names no source either.
        let source = selected.as_deref().and_then(|path| {
            if !on_disk(&self.git_status_status(checkout, path)) {
                return None;
            }
            let (repo, checkout) = self.document_source(checkout)?;
            Some((repo, checkout, path.to_owned()))
        });
        let selected = selected.as_ref();
        // Every note in the round, and not only the ones on screen: a save sends
        // the review, not the file that happens to be open in it.
        let note_count = self.review.notes_for(checkout, None);
        // Name the last export only for its checkout and the files it covered.
        // All changes keeps the checkout-wide receipt; file navigation only hides it.
        let exported = self
            .review
            .exported
            .as_ref()
            .filter(|export| {
                export.checkout_id == *checkout
                    && selected.is_none_or(|path| export.note_paths.contains(path))
            })
            .map(|export| export.path.display().to_string());

        let notes = self
            .review
            .notes
            .get(checkout)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let summary = (!notes.is_empty()).then(|| {
            let label = review_note_summary(notes.len(), note_count);
            let ready = self.diff_pane.diff_view.as_ref().is_some_and(|view| {
                view.owner == *owner && notes.iter().any(|note| view.ready.contains(&note.path))
            });
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id("review-note-count")
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(roles.text_muted)
                        .child(
                            gpui_kit::component::Icon::new(IconName::MessageSquare).size(px(12.)),
                        )
                        .aria_label(format!("Review notes: {label}"))
                        .child(label),
                )
                .when(ready, |row| {
                    row.children(
                        [
                            (
                                "review-previous",
                                IconName::ChevronUp,
                                "Previous loaded note",
                                false,
                            ),
                            (
                                "review-next",
                                IconName::ChevronDown,
                                "Next loaded note",
                                true,
                            ),
                        ]
                        .map(|(id, icon, help, forward)| {
                            use gpui_kit::component::Disableable;
                            Button::new(id)
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(icon)
                                .accessibility_label(help)
                                .resting_tooltip(help)
                                .disabled(self.review.composer.is_some())
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.step_review_note(forward, cx)
                                }))
                        }),
                    )
                })
                .into_any_element()
        });
        let has_outdated = notes.iter().any(|note| note.outdated);
        let weak = cx.weak_entity();
        let close = weak.clone();
        div()
            .id("review-toolbar")
            .test_support()
            .bg(self
                .frame
                .material
                .work_surface(roles.content, self.frame.appearance.diff_opacity))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(2.))
            .flex_none()
            .min_w_0()
            .text_size(px(12.))
            .border_b_1()
            .border_color(roles.border)
            .child(review_title_row(
                ReviewHeading {
                    title,
                    checkout,
                    selected,
                    source,
                },
                (&weak, close),
                roles,
                &self.review,
                note_count,
                (suggest_disabled, suggest_help),
            ))
            .child(review_secondary_row(
                &weak,
                roles,
                &self.review,
                summary,
                (
                    self.review_change_stats(checkout, selected.map(String::as_str), roles),
                    self.context_controls(cx),
                ),
                has_outdated,
                exported,
            ))
            .into_any_element()
    }

    fn diff_patch_element(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(owner) = self.diff_pane.open_diff.clone() else {
            self.diff_pane.park_diff(cx);
            self.diff_pane.prune_diff_cache(&mut self.files_panel);
            return None;
        };
        let (checkout, selected) = &owner;
        if self.navigation.active_checkout.as_ref() != Some(checkout) {
            return None;
        }
        let roles = Roles::of(cx);
        // The size the code in the diff is drawn at, which is the size the
        // document beside it is drawn at too.
        let mono = Theme::global(cx).mono_font_size;
        let paths = if let Some(path) = selected {
            vec![path.clone()]
        } else if let Some(status) = self.files_panel.git_status.get(checkout) {
            status.files.iter().map(|file| file.path.clone()).collect()
        } else {
            Vec::new()
        };
        let mut notices = self.diff_notices(&owner, &paths);
        let bookmark = self.sync_diff_view(&owner, &paths, window, cx);
        let view = self.diff_pane.diff_view.as_mut()?;
        if selected.is_none() {
            let files = self
                .files_panel
                .git_status
                .get(checkout)
                .map(|status| status.files.as_slice())
                .unwrap_or_default();
            sync_header_stats(&mut view.header_stats, files);
        }
        let stats = view.header_stats.clone();
        notices.extend(
            view.parse_errors
                .iter()
                .filter(|(path, _)| {
                    selected.is_some()
                        || self
                            .diff_pane
                            .expanded_diffs
                            .contains(&(checkout.clone(), (*path).clone()))
                })
                .map(|(path, error)| (path.clone(), (error.clone(), false))),
        );
        let state = view.state.clone();
        let ready_paths = view.ready.clone();
        let current_note = self
            .diff_pane
            .pending_note
            .clone()
            .or_else(|| view.note_cursor.clone())
            .filter(|_| self.review.composer.is_none());
        view.geometry = Default::default();
        let pinned_layout = view.geometry.clone();
        // A bulk update rebuilds the list at most once per direction, even
        // for a large comparison with hundreds of unloaded headers.
        let all = selected.is_none();
        let mut collapse = Vec::new();
        let mut expand = Vec::new();
        let retained = state.read(cx);
        for file in retained.files() {
            let path = file.path();
            let folded = !ready_paths.contains(path.as_str())
                || (all
                    && !self
                        .diff_pane
                        .expanded_diffs
                        .contains(&(checkout.clone(), path.to_string())));
            if folded != retained.is_file_collapsed(path) {
                if folded {
                    collapse.push(path.clone());
                } else {
                    expand.push(path.clone());
                }
            }
        }
        if !collapse.is_empty() || !expand.is_empty() {
            state.update(cx, |state, cx| {
                state.set_files_collapsed(collapse, true, cx);
                state.set_files_collapsed(expand, false, cx);
            });
        }
        let preview = self.update_comment_drag(cx);
        let weak = cx.weak_entity();
        // Each rendered row owns the weak handle for the action it offers.
        let header_weak = weak.clone();
        let annotation_weak = weak.clone();
        let mut annotations = notices
            .keys()
            .map(|path| DiffAnnotation::file(format!("diff-notice-{path}"), path.clone()))
            .collect::<Vec<_>>();
        let note_views = self.review_annotations(checkout, &paths, &ready_paths, &mut annotations);
        if self.diff_pane.note_target.as_ref().is_some_and(|id| {
            !self
                .review
                .included_notes(checkout)
                .any(|note| &note.id == id)
        }) {
            self.diff_pane.note_target = None;
        }
        let include_outdated = self.review.include_outdated;
        let composer =
            self.review.composer.as_ref().filter(|composer| {
                composer.checkout_id == *checkout && paths.contains(&composer.path)
            });
        let editing = composer.is_some_and(|draft| draft.editing_id.is_some());
        let composer_input = composer.map(|composer| composer.input.clone());
        let collapsed_preview = composer.filter(|draft| draft.collapsed).map(|draft| {
            let value = draft.input.read(cx).value();
            let line = value
                .lines()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("Empty note");
            line.chars().take(120).collect::<String>()
        });
        let stale = composer.is_some_and(|draft| !draft.current(self));
        // Preview the range without moving the card or changing the draft.
        let display_span = composer.map(|draft| preview.unwrap_or_else(|| draft.span()));
        let steps = [Edge::Start, Edge::End].map(|edge| {
            [-1, 1].map(|delta| {
                let draft = composer.filter(|_| !stale).ok_or(CHANGED)?;
                draft
                    .source
                    .as_ref()
                    .ok_or(CHANGED)?
                    .step(display_span.ok_or(CHANGED)?, edge, delta)
                    .map(|_| ())
            })
        });
        let composer_can_save = composer.is_some_and(|draft| {
            draft.can_save(self)
                && !draft.input.read(cx).value().trim().is_empty()
                && !draft.replacement_unchanged(cx)
        });
        let can_collapse =
            composer.is_some_and(|draft| !draft.collapsed && draft.has_changes(&self.review, cx));
        let suggestion = composer.is_some_and(|draft| draft.suggestion);
        let suggest_disabled = stale
            || suggestion
            || collapsed_preview.is_some()
            || composer.is_none_or(|draft| !draft.input.read(cx).value().is_empty());
        let suggest_help = if composer.is_none() {
            "Hover a line and click + to suggest changes to its code."
        } else if collapsed_preview.is_some() {
            "Resume the draft first."
        } else if stale {
            CHANGED
        } else if suggestion {
            "Already editing a replacement"
        } else if suggest_disabled {
            "Start with an empty comment to suggest code."
        } else {
            "Edit the selected lines as replacement code."
        };
        let composer_lines = display_span
            .map(|span| (span.start, span.end))
            .unwrap_or_default();
        let composer_side = display_span.map(|span| span.side.as_str()).unwrap_or("new");
        if let Some(composer) = composer {
            // The card stays on the line that opened it, even when its range changes.
            let anchor = DiffLinePosition::new(
                composer.path.clone(),
                match composer.anchor.0 {
                    ReviewSide::Old => DiffSide::Original,
                    ReviewSide::New => DiffSide::Modified,
                },
                composer.anchor.1,
            );
            if !stale && state.read(cx).has_line(&anchor) {
                annotations.push(DiffAnnotation::line("review-composer", anchor.clone()));
            } else {
                annotations.push(DiffAnnotation::file(
                    "review-composer",
                    composer.path.clone(),
                ));
            }
            if let Some(view) = self
                .diff_pane
                .diff_view
                .as_mut()
                .filter(|view| view.resume_composer && view.ready.contains(&composer.path))
                && !state.read(cx).is_file_collapsed(&composer.path)
            {
                // Wait for the patch, then reveal the same attachment as the card.
                view.resume_composer = false;
                state.update(cx, |state, cx| {
                    if !stale && state.has_line(&anchor) {
                        state.scroll_to_line(anchor, cx);
                    } else {
                        state.scroll_to_file(&composer.path, cx);
                    }
                });
                if !composer.collapsed {
                    let focus = composer.input.read(cx).focus_handle(cx);
                    window.defer(cx, move |window, cx| focus.focus(window, cx));
                }
            }
        } else if self.review.composer.is_none()
            && let Some(view) = self.diff_pane.diff_view.as_mut()
        {
            view.resume_composer = false;
        }
        // An explicit note selection wins over the previous viewport and
        // any unrelated draft. Consume the jump only after its patch arrives.
        if let Some(view) = self.diff_pane.diff_view.as_mut() {
            if let Some(anchor) = bookmark
                && self.diff_pane.pending_note.is_none()
                && state.read(cx).has_line(&anchor)
            {
                state.update(cx, |state, cx| state.scroll_to_line(anchor, cx));
            }
            if let Some(path) = selected
                && ready_paths.contains(path)
                && let Some(id) = self.diff_pane.pending_note.take()
                && let Some(note) = self
                    .review
                    .notes
                    .get(checkout)
                    .into_iter()
                    .flatten()
                    .find(|note| note.id == id && note.path == *path)
            {
                self.review.marked = Some(id.clone());
                let anchor = view.review_anchor(note, cx);
                view.note_cursor = Some(id);
                state.update(cx, |state, cx| {
                    if let Some(anchor) = anchor {
                        state.scroll_to_line(anchor, cx);
                    } else {
                        state.scroll_to_file(path, cx);
                    }
                });
            }
        }
        let checkout_id = checkout.clone();
        let id = checkout.clone();
        // The header row answers for the diff's own chevron, so it needs the
        // checkout the change set belongs to as well as the file.
        let header_id = checkout.clone();
        let header_state = state.clone();
        let pinned_stats = stats.clone();
        let pinned_state = header_state.clone();
        let pinned_weak = header_weak.clone();
        let pinned_id = header_id.clone();
        let viewer = Diff::new(&state)
            .header_visible(selected.is_none())
            // The header of the file being read stays at the top of the pane
            // while its rows scroll under it, so a long file keeps saying
            // which file it is.
            .sticky_header(true)
            // The pane is as wide as the pane, and no wider: a long line wraps
            // rather than dragging a sideways scroller under the code, so the
            // header row stays where it is — the letter, the path and the counts
            // answer what changed without scrolling after them.
            .soft_wrap(true)
            .text_cursor(gpui_kit::CursorStyle::IBeam)
            .font_family(UI_FONT_FAMILY)
            .text_size(px(DIFF_CHROME_PX))
            .render_header(move |file, _window, _cx| {
                diff_file_header_row(
                    file,
                    false,
                    &stats,
                    &header_state,
                    &header_weak,
                    &header_id,
                    roles,
                )
            })
            .render_pinned_header(move |file, _window, _cx| {
                let layout = pinned_layout.clone();
                div()
                    .relative()
                    .w_full()
                    .on_prepaint(move |bounds, _, _| {
                        layout.borrow_mut().pinned_bottom = bounds.bottom()
                    })
                    .child(diff_file_header_row(
                        file,
                        true,
                        &pinned_stats,
                        &pinned_state,
                        &pinned_weak,
                        &pinned_id,
                        roles,
                    ))
            })
            .annotations(annotations)
            .render_annotation(move |annotation, _window, _cx| {
                diff_annotation_element(
                    annotation,
                    roles,
                    mono,
                    ComposerInputs {
                        input: composer_input.as_ref(),
                        suggestion,
                        collapsed_preview: collapsed_preview.as_deref(),
                        can_collapse,
                        suggest: (suggest_disabled, suggest_help),
                        steps,
                        stale,
                        lines: composer_lines,
                        side: composer_side,
                        can_save: composer_can_save,
                        editing,
                    },
                    (
                        &note_views,
                        &notices,
                        include_outdated,
                        current_note.as_deref(),
                    ),
                    (&checkout_id, &id, &annotation_weak),
                )
            })
            .size_full()
            .bg(self
                .frame
                .material
                .work_surface(roles.content, self.frame.appearance.diff_opacity))
            .text_color(roles.content_text);
        let (viewer, dispatcher) = self.comment_lane(viewer, roles, window, cx);
        let body = if paths.is_empty() {
            self.diff_empty_change_set_element(checkout, cx)
        } else {
            viewer.into_any_element()
        };
        Some(
            div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .text_color(roles.text)
                .child(self.review_toolbar_element(
                    &owner,
                    suggest_disabled,
                    suggest_help,
                    roles,
                    cx,
                ))
                .child(
                    div()
                        .id("review-patch")
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .when(paths.is_empty(), |patch| patch.bg(roles.surface_base))
                        .child(body)
                        .child(dispatcher),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{binary_notice, on_disk, sync_header_stats, DiffStats};
    use muster_core::navigation::{ChangedFile, ImageFormat};

    #[test]
    fn header_stats_share_unchanged_frames_but_follow_status_independently_of_the_patch() {
        let mut files = [ChangedFile {
            path: "src/main.rs".into(),
            old_path: None,
            status: "M".into(),
            additions: Some(2),
            deletions: Some(1),
        }];
        let mut stats = DiffStats::default();
        sync_header_stats(&mut stats, &files);
        let previous = stats.clone();
        sync_header_stats(&mut stats, &files);
        assert!(std::rc::Rc::ptr_eq(&stats, &previous));

        files[0].status = "D".into();
        sync_header_stats(&mut stats, &files);
        assert!(!on_disk(&stats["src/main.rs"].status));
        assert!(on_disk(&previous["src/main.rs"].status));
        files[0].additions = None;
        sync_header_stats(&mut stats, &files);
        assert_eq!(stats["src/main.rs"].added, None);
        files[0].deletions = Some(8);
        sync_header_stats(&mut stats, &files);
        assert_eq!(stats["src/main.rs"].removed, Some(8));
        files[0].path = "src/lib.rs".into();
        sync_header_stats(&mut stats, &files);
        assert!(stats.contains_key("src/lib.rs"));
        sync_header_stats(&mut stats, &[]);
        assert!(stats.is_empty());
    }

    /// A change that removed the file is the one change with nothing behind its
    /// path, and the letter saying so is the letter the row already wears.
    #[test]
    fn a_removed_file_has_no_source_to_offer() {
        for status in ["D", " D", "MD", "AD", "DD"] {
            assert!(!on_disk(status), "{status}");
        }
        for status in [
            "", "M", " M", "A", "AM", "??", "R", "R ", "C", "T", "MM", "UU",
        ] {
            assert!(on_disk(status), "{status}");
        }
    }

    /// A change with no text names the change, and the letter Git already put on
    /// the row is what says which change it is.
    #[test]
    fn a_change_with_no_text_says_which_one_it_is() {
        assert_eq!(
            binary_notice(Some(ImageFormat::Png), "??"),
            "Image added · png."
        );
        assert_eq!(
            binary_notice(Some(ImageFormat::Png), "A"),
            "Image added · png."
        );
        assert_eq!(
            binary_notice(Some(ImageFormat::Jpeg), "D"),
            "Image removed · jpeg."
        );
        assert_eq!(
            binary_notice(Some(ImageFormat::WebP), "M"),
            "Image changed · webp."
        );
        // Not a picture: the notice keeps saying what it is, because that is the
        // only thing it knows.
        assert_eq!(
            binary_notice(None, "M"),
            "Binary file; text diff is unavailable."
        );
    }

    /// A file whose bytes named no picture is not named by its extension, so the
    /// wording that adds, removes and changes an image is reachable only for an
    /// image, and a non-image says the same thing whichever letter Git gave it.
    #[test]
    fn a_file_with_no_picture_says_the_same_thing_whatever_changed() {
        for status in ["??", "A", "D", "M", "R", "MM"] {
            assert_eq!(
                binary_notice(None, status),
                "Binary file; text diff is unavailable.",
                "{status}"
            );
        }
    }
}
