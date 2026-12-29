//! Native navigation state. Live terminal entities belong to the window, not this model.
//! Discovery merges membership without replacing newer selection or live session order.

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::path::Path;

use muster_core::navigation::{NavigationState, OpenedDirectory, PanelLayout};
use muster_core::review::ReviewStorage;
use muster_core::workspace::{Checkout, Repo, RepoKind, Session};

use crate::app::{ViewKind, ViewPin};

/// The two sides of a live-session gap can have views and pending launches between them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropEdge {
    BeforeNext,
    AfterPrevious,
}

/// Ordering and lifetime belong to the row, not to the destination's identity.
pub(crate) struct ViewSlot {
    before: usize,
    pub(crate) pin: ViewPin,
    temporary: bool,
}

#[derive(Default)]
pub(crate) struct Navigation {
    pub repos: Vec<Repo>,
    pub active_checkout: Option<String>,
    pub active_session: Option<String>,
    pub home: Option<String>,
    pub archived: HashSet<String>,
    pub folded_repos: HashSet<String>,
    pub folded_checkouts: HashSet<String>,
    pub selected_by_checkout: HashMap<String, String>,
    pub pending: HashMap<String, String>,
    /// Terminal slots (including pending launches) before each window-local view.
    /// Sessions keep their own drag order; focusing a view never moves it.
    pub(crate) views: Vec<ViewSlot>,
    pending_slots: HashMap<String, usize>,
    pub revision: u64,
    pub sidebar_width: f32,
    /// The Files and Changes panel's own width, while the panel is a column of
    /// its own at the right of the window.
    pub panel_width: f32,
    /// The share of the column's height the sidebar takes, while the Files and
    /// Changes panel sits under it.
    ///
    /// The split is a share of the column's height rather than a fixed height
    /// each, so the column divides the way it was drawn whatever the window's
    /// height is.
    pub column_sidebar_share: f32,
    pub review_storage: ReviewStorage,
    pub viewed_diffs: Vec<muster_core::navigation::ViewedDiff>,
    pub panels_visible: bool,
    pub files_panel_visible: bool,
    /// Where the Files and Changes panel sits: its own column, or under the
    /// sidebar in the sidebar's own column.
    pub panel_layout: PanelLayout,
}

impl Navigation {
    pub fn new() -> Self {
        Self {
            sidebar_width: 240.,
            panel_width: 280.,
            column_sidebar_share: 0.6,
            panels_visible: true,
            files_panel_visible: true,
            panel_layout: PanelLayout::default(),
            ..Self::default()
        }
    }

    /// Take the persisted shape into this window's navigation.
    ///
    /// The file keeps where the panels sit and how big they are, so a window
    /// that is opened again draws them where they were left.
    pub fn restore(&mut self, state: &NavigationState) {
        self.sidebar_width = state.sidebar_width;
        self.panel_width = state.panel_width;
        self.column_sidebar_share = state.column_sidebar_share;
        self.review_storage = state.review_storage;
        self.viewed_diffs.clone_from(&state.viewed_diffs);
        self.panel_layout = state.panel_layout;
        self.archived = state.archived_checkout_ids.iter().cloned().collect();
    }

    pub fn checkout(&self, id: &str) -> Option<&Checkout> {
        self.repos
            .iter()
            .flat_map(|repo| &repo.checkouts)
            .find(|item| item.id == id)
    }

    /// Keep file reads, document saves and Git requests paired with
    /// their owning repo, even if the active worktree changes later.
    pub(crate) fn checkout_snapshot(&self, id: &str) -> Option<(Repo, Checkout)> {
        self.repos.iter().find_map(|repo| {
            let checkout = repo.checkouts.iter().find(|checkout| checkout.id == id)?;
            Some((repo.clone(), checkout.clone()))
        })
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.repos
            .iter()
            .flat_map(|repo| &repo.checkouts)
            .flat_map(|checkout| &checkout.sessions)
            .find(|item| item.id == id)
    }

    /// Background refresh only changes membership, never navigation. Keep a vanished
    /// checkout with its live sessions, reporting it missing instead of losing ownership.
    pub fn merge(&mut self, opened: OpenedDirectory, select: bool) {
        self.merge_repo(opened.repo);
        if select && !self.archived.contains(&opened.checkout_id) {
            self.select_checkout(&opened.checkout_id);
        }
    }

    /// Returns whether discovery changed anything visible, including branch and HEAD changes.
    pub(crate) fn merge_repo(&mut self, mut repo: Repo) -> bool {
        if let Some(previous) = self.repos.iter_mut().find(|old| old.id == repo.id) {
            repo.created_at.clone_from(&previous.created_at);
            for checkout in &mut repo.checkouts {
                if let Some(old) = previous.checkouts.iter().find(|old| old.id == checkout.id) {
                    checkout.sessions.clone_from(&old.sessions);
                }
            }
            for old in &previous.checkouts {
                if !repo.checkouts.iter().any(|item| item.id == old.id) {
                    let mut missing = old.clone();
                    missing.is_missing = true;
                    repo.checkouts.push(missing);
                }
            }
            // Discovery stamps each read. Keep the stamp without repainting for it.
            previous.last_opened_at.clone_from(&repo.last_opened_at);
            if *previous == repo {
                return false;
            }
            *previous = repo;
        } else {
            self.repos.push(repo);
        }
        true
    }

    pub fn restore_active_checkout(&mut self, checkout_id: Option<&str>) -> bool {
        checkout_id.is_some_and(|id| self.select_checkout(id))
    }

    pub fn select_checkout(&mut self, id: &str) -> bool {
        self.select_workdir(id, false)
    }

    /// As with a running terminal, revisiting an in-memory buffer does
    /// not require a live worktree. This never opens a file or a shell.
    pub(crate) fn select_retained_document(&mut self, id: &str) -> bool {
        self.select_workdir(id, true)
    }

    fn select_workdir(&mut self, id: &str, allow_missing: bool) -> bool {
        let Some(checkout) = self.checkout(id) else {
            return false;
        };
        if (!allow_missing && checkout.is_missing) || self.archived.contains(id) {
            return false;
        }
        let session = self
            .selected_by_checkout
            .get(id)
            .filter(|selected| {
                checkout
                    .sessions
                    .iter()
                    .any(|session| &session.id == *selected)
            })
            .cloned()
            .or_else(|| checkout.sessions.last().map(|session| session.id.clone()));
        self.active_checkout = Some(id.into());
        self.active_session = session;
        self.revision += 1;
        true
    }

    pub fn select_session(&mut self, id: &str) -> bool {
        let Some(session) = self.session(id) else {
            return false;
        };
        let checkout = &session.checkout_id;
        if self.archived.contains(checkout) {
            return false;
        }
        // An attached terminal can outlive its directory. Selecting it does
        // not make that directory available for checkout-level actions.
        let checkout = checkout.clone();
        self.active_checkout = Some(checkout.clone());
        self.active_session = Some(id.into());
        self.selected_by_checkout.insert(checkout, id.into());
        self.revision += 1;
        true
    }

    #[cfg(test)]
    pub fn add_session(&mut self, session: Session, requested_revision: Option<u64>) -> bool {
        self.try_add_session(session, requested_revision, || Ok::<_, ()>(()))
            .unwrap()
            .is_some()
    }

    /// Reject stale destinations before starting the shell, and publish the
    /// session only after startup succeeds so failure cannot change selection.
    pub(crate) fn try_add_session<T, E>(
        &mut self,
        session: Session,
        requested_revision: Option<u64>,
        start: impl FnOnce() -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Some(checkout) = self
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == session.checkout_id && !checkout.is_missing)
        else {
            return Ok(None);
        };
        if self.archived.contains(&checkout.id) {
            return Ok(None);
        }
        let terminal = start()?;
        let id = session.id.clone();
        let at = self
            .pending_slots
            .get(&id)
            .map_or(checkout.sessions.len(), |slot| {
                let earlier = self
                    .pending_slots
                    .iter()
                    .filter(|(key, index)| {
                        **index < *slot && self.pending.get(*key) == Some(&checkout.id)
                    })
                    .count();
                slot.saturating_sub(earlier).min(checkout.sessions.len())
            });
        checkout.sessions.insert(at, session);
        if Some(self.revision) == requested_revision {
            self.select_session(&id);
        }
        Ok(Some(terminal))
    }

    pub(crate) fn reserve_terminal(&mut self, id: &str, checkout: &str) {
        self.pending_slots
            .insert(id.to_owned(), self.slot_count(checkout));
        self.pending.insert(id.to_owned(), checkout.to_owned());
    }

    pub(crate) fn finish_terminal_request(&mut self, id: &str) {
        let Some(owner) = self.pending.remove(id) else {
            return;
        };
        if let Some(slot) = self.pending_slots.remove(id)
            && self.session(id).is_none()
        {
            self.remove_slot(&owner, slot);
        }
    }

    fn remove_slot(&mut self, checkout: &str, index: usize) {
        for view in &mut self.views {
            if view.pin.checkout_id == checkout && view.before > index {
                view.before -= 1;
            }
        }
        for (id, slot) in &mut self.pending_slots {
            if self.pending.get(id).is_some_and(|owner| owner == checkout) && *slot > index {
                *slot -= 1;
            }
        }
    }

    /// Even at the same live index, dragging to the far edge of the gap can move a row.
    pub(crate) fn drop_crosses_rows(&self, checkout: &str, index: usize, edge: DropEdge) -> bool {
        let slot = self.session_slot(checkout, index);
        let (boundary, pending) = match edge {
            DropEdge::BeforeNext => (slot + 1, Some(slot + 1)),
            DropEdge::AfterPrevious => (slot, slot.checked_sub(1)),
        };
        self.views_in(checkout)
            .any(|(before, _)| before == boundary)
            || pending.is_some_and(|slot| self.pending_slot(checkout, slot))
    }

    /// Menu moves only swap live sessions. A drop also moves the physical slot.
    pub(crate) fn move_drop_slot(
        &mut self,
        checkout: &str,
        from: usize,
        to: usize,
        edge: DropEdge,
    ) {
        self.remove_slot(checkout, self.session_slot(checkout, from));
        self.insert_slot(checkout, to, edge);
    }

    fn insert_slot(&mut self, target: &str, index: usize, edge: DropEdge) {
        let slot = match edge {
            DropEdge::BeforeNext => self.session_slot(target, index),
            DropEdge::AfterPrevious => self.session_slot(target, index - 1) + 1,
        };
        for view in &mut self.views {
            if view.pin.checkout_id == target
                && (view.before > slot || (view.before == slot && edge == DropEdge::AfterPrevious))
            {
                view.before += 1;
            }
        }
        for (id, before) in &mut self.pending_slots {
            if *before >= slot && self.pending.get(id).is_some_and(|owner| owner == target) {
                *before += 1;
            }
        }
    }

    pub(crate) fn slot_count(&self, checkout: &str) -> usize {
        self.checkout(checkout).map_or(0, |c| c.sessions.len())
            + self
                .pending
                .values()
                .filter(|id| id.as_str() == checkout)
                .count()
    }

    pub(crate) fn pending_slot(&self, checkout: &str, slot: usize) -> bool {
        self.pending_slots.iter().any(|(id, index)| {
            *index == slot && self.pending.get(id).is_some_and(|owner| owner == checkout)
        })
    }

    fn session_slot(&self, checkout: &str, index: usize) -> usize {
        (0..=index + self.pending_slots.len())
            .filter(|&slot| !self.pending_slot(checkout, slot))
            .nth(index)
            .expect("at most one slot per pending terminal")
    }

    pub(crate) fn pin_view(&mut self, pin: ViewPin) {
        if let Some(slot) = self.views.iter_mut().find(|slot| slot.pin == pin) {
            slot.temporary = false;
            return;
        }
        self.views.push(ViewSlot {
            before: self.slot_count(&pin.checkout_id),
            pin,
            temporary: false,
        });
    }

    /// Reuse the physical slot even if new terminals have opened since.
    /// A visit never demotes a permanent row or overwrites a different preview
    /// when the destination already has its own row.
    pub(crate) fn preview_view(&mut self, pin: ViewPin) -> Option<ViewPin> {
        if self.views.iter().any(|slot| slot.pin == pin) {
            return None;
        }
        if let Some(slot) = self.views.iter_mut().find(|slot| {
            slot.temporary && slot.pin.checkout_id == pin.checkout_id && slot.pin.kind == pin.kind
        }) {
            return Some(std::mem::replace(&mut slot.pin, pin));
        }
        self.views.push(ViewSlot {
            before: self.slot_count(&pin.checkout_id),
            pin,
            temporary: true,
        });
        None
    }

    pub(crate) fn is_preview(&self, pin: &ViewPin) -> bool {
        self.views
            .iter()
            .any(|slot| slot.temporary && slot.pin == *pin)
    }

    pub(crate) fn keep_view(&mut self, checkout: &str, kind: ViewKind, path: &str) {
        if let Some(slot) = self.views.iter_mut().find(|slot| {
            slot.temporary
                && slot.pin.kind == kind
                && slot.pin.checkout_id == checkout
                && slot.pin.path.as_deref() == Some(path)
        }) {
            slot.temporary = false;
        }
    }

    pub(crate) fn views_in<'a>(
        &'a self,
        checkout: &'a str,
    ) -> impl Iterator<Item = (usize, &'a crate::app::ViewPin)> {
        self.views
            .iter()
            .filter(move |slot| slot.pin.checkout_id == checkout)
            .map(|slot| (slot.before, &slot.pin))
    }

    pub fn remove_session(&mut self, id: &str) {
        if let Some((checkout, index)) = self
            .repos
            .iter_mut()
            .flat_map(|r| &mut r.checkouts)
            .find_map(|c| {
                let index = c.sessions.iter().position(|session| session.id == id)?;
                c.sessions.remove(index);
                Some((c.id.clone(), index))
            })
        {
            let slot = self.session_slot(&checkout, index);
            self.remove_slot(&checkout, slot);
        }
        self.selected_by_checkout
            .retain(|_, selected| selected != id);
        if self.active_session.as_deref() == Some(id) {
            self.active_session = self
                .active_checkout
                .as_deref()
                .and_then(|id| self.checkout(id))
                .and_then(|checkout| checkout.sessions.last())
                .map(|session| session.id.clone());
        }
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let has_control = name.chars().any(char::is_control);
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 || has_control {
            return Err(
                "Terminal names must contain 1–60 characters, without control characters.".into(),
            );
        }
        let session = self
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .flat_map(|checkout| &mut checkout.sessions)
            .find(|session| session.id == id)
            .ok_or("This terminal has already closed.")?;
        session.name = name.into();
        Ok(())
    }

    /// A row move does not imply a shell `cd`. The host must never feed directory
    /// changes to a foreground TUI, and reports the unchanged cwd separately.
    pub fn move_session(&mut self, id: &str, target: &str, index: usize) -> Result<(), String> {
        if !self
            .checkout(target)
            .is_some_and(|checkout| !checkout.is_missing)
            || self.archived.contains(target)
        {
            return Err("The destination directory is unavailable.".into());
        }
        let mut session = self
            .session(id)
            .cloned()
            .ok_or("This terminal has already closed.")?;
        if session.checkout_id == target {
            let checkout = self
                .repos
                .iter_mut()
                .flat_map(|repo| &mut repo.checkouts)
                .find(|checkout| checkout.id == target)
                .expect("validated destination");
            checkout.sessions.retain(|session| session.id != id);
            checkout
                .sessions
                .insert(index.min(checkout.sessions.len()), session);
            return Ok(());
        }
        self.remove_session(id);
        session.checkout_id = target.into();
        let index = index.min(
            self.checkout(target)
                .expect("validated destination")
                .sessions
                .len(),
        );
        self.insert_slot(target, index, DropEdge::BeforeNext);
        let destination = self
            .repos
            .iter_mut()
            .flat_map(|repo| &mut repo.checkouts)
            .find(|checkout| checkout.id == target)
            .expect("validated destination");
        destination
            .sessions
            .insert(index.min(destination.sessions.len()), session);
        self.select_session(id);
        Ok(())
    }

    /// The panel's home workdir, and where it sits in the panel's order.
    ///
    /// It is the workdir that owns the home checkout, and it is where the
    /// panel starts: it keeps its place, and nothing is put above it.
    pub fn home_index(&self) -> Option<usize> {
        let home = self.home.as_deref()?;
        self.repos
            .iter()
            .position(|repo| repo.checkouts.iter().any(|checkout| checkout.id == home))
    }

    /// Whether a workdir may take a slot in the panel's order.
    ///
    /// The home workdir is a wall: it keeps its place, and no workdir crosses
    /// it, so nothing is ever put above it. Every other workdir is free.
    fn allowed_slot(&self, from: usize, slot: usize) -> bool {
        let Some(home) = self.home_index() else {
            return true;
        };
        if from == home {
            return false;
        }
        if from < home {
            slot < home
        } else {
            slot > home
        }
    }

    /// The slot a workdir takes when it is put down at a boundary.
    ///
    /// The boundary is a place between two workdirs in the panel's order: `0`
    /// is above the first one and the count of workdirs is below the last one.
    /// The slot is the index the workdir takes in the panel's order after the
    /// move. `None` is a drop that moves nothing: the workdir is already
    /// there, or it would be put above the home workdir.
    pub fn workdir_slot(&self, id: &str, boundary: usize) -> Option<usize> {
        let from = self.repos.iter().position(|repo| repo.id == id)?;
        // The boundary is counted in the panel's order as it is drawn, and the
        // workdir that is carried is still on it: the workdir it lands before
        // is one place further down when the carried one is above it.
        let slot = boundary - usize::from(from < boundary);
        if slot == from || !self.allowed_slot(from, slot) {
            return None;
        }
        Some(slot)
    }

    /// Move a workdir to another place in the panel.
    ///
    /// The slot is the index the workdir takes in the panel's order after the
    /// move: the number of workdirs that end up above it. The home workdir is
    /// the one that does not move, and nothing is put above it.
    pub fn move_repo(&mut self, id: &str, slot: usize) -> Result<(), String> {
        let from = self
            .repos
            .iter()
            .position(|repo| repo.id == id)
            .ok_or("This workdir is no longer registered.")?;
        if self.home_index() == Some(from) {
            return Err("The home workdir always comes first.".into());
        }
        if !self.allowed_slot(from, slot) {
            return Err("Nothing is put above the home workdir.".into());
        }
        let repo = self.repos.remove(from);
        self.repos.insert(slot.min(self.repos.len()), repo);
        Ok(())
    }

    pub fn archive(&mut self, id: &str) -> Result<(), String> {
        let checkout = self.checkout(id).ok_or("This worktree no longer exists.")?;
        if checkout.is_primary
            || checkout.is_missing
            || self.home.as_deref() == Some(id)
            || !checkout.sessions.is_empty()
            || self.pending.values().any(|pending| pending == id)
            || !self.repos.iter().any(|repo| {
                repo.kind == RepoKind::Git && repo.checkouts.iter().any(|item| item.id == id)
            })
        {
            return Err(
                "Only available worktrees without terminal sessions can be archived.".into(),
            );
        }
        let fallback = self
            .repos
            .iter()
            .find(|repo| repo.checkouts.iter().any(|checkout| checkout.id == id))
            .and_then(|repo| {
                repo.checkouts.iter().find(|checkout| {
                    checkout.is_primary
                        && !checkout.is_missing
                        && !self.archived.contains(&checkout.id)
                })
            })
            .map(|checkout| checkout.id.clone());
        self.archived.insert(id.into());
        self.selected_by_checkout.remove(id);
        if self.active_checkout.as_deref() == Some(id) {
            self.active_checkout = fallback;
            self.active_session = None;
        }
        self.revision += 1;
        Ok(())
    }

    /// Forget a worktree after Core has confirmed that Git removed its selected path.
    pub fn forget_removed_worktree(&mut self, id: &str) -> Result<(), String> {
        let repo_index = self
            .repos
            .iter()
            .position(|repo| {
                repo.kind == RepoKind::Git
                    && repo.checkouts.iter().any(|checkout| checkout.id == id)
            })
            .ok_or("This Git worktree no longer exists.")?;
        let repo = &self.repos[repo_index];
        let checkout = repo
            .checkouts
            .iter()
            .find(|checkout| checkout.id == id)
            .expect("located checkout");
        if checkout.is_primary
            || self.home.as_deref() == Some(id)
            || !checkout.sessions.is_empty()
            || self.pending.values().any(|pending| pending == id)
        {
            return Err(
                "Only a non-primary worktree without terminal activity can be deleted.".into(),
            );
        }
        let fallback = repo
            .checkouts
            .iter()
            .find(|item| item.is_primary && !self.archived.contains(&item.id))
            .map(|item| item.id.clone());
        let was_active = self.active_checkout.as_deref() == Some(id);
        self.repos[repo_index]
            .checkouts
            .retain(|checkout| checkout.id != id);
        self.archived.remove(id);
        self.selected_by_checkout.remove(id);
        if was_active {
            self.active_checkout = None;
            self.active_session = None;
        }
        self.revision += 1;
        if was_active && let Some(fallback) = fallback {
            self.select_checkout(&fallback);
        }
        Ok(())
    }

    pub fn dismiss_missing_checkout(&mut self, id: &str) -> Result<(), String> {
        let Some(repo_index) = self.repos.iter().position(|repo| {
            repo.kind == RepoKind::Git && repo.checkouts.iter().any(|checkout| checkout.id == id)
        }) else {
            return Err("This missing Git worktree no longer exists.".into());
        };
        let repo = &self.repos[repo_index];
        let checkout = repo
            .checkouts
            .iter()
            .find(|checkout| checkout.id == id)
            .expect("located checkout");
        if checkout.is_primary || !checkout.is_missing || self.home.as_deref() == Some(id) {
            return Err("Only a non-primary missing worktree can be hidden.".into());
        }
        if !checkout.sessions.is_empty() || self.pending.values().any(|pending| pending == id) {
            return Err("Close this worktree's terminal sessions before hiding it.".into());
        }
        let fallback = repo
            .checkouts
            .iter()
            .find(|item| item.is_primary && !item.is_missing && !self.archived.contains(&item.id))
            .map(|item| item.id.clone());
        let was_active = self.active_checkout.as_deref() == Some(id);
        // Keep the suppression across discovery and restart: Git still lists the stale
        // registration. Missing entries are never offered by the restore command.
        self.archived.insert(id.into());
        self.selected_by_checkout.remove(id);
        if was_active {
            self.active_checkout = None;
            self.active_session = None;
        }
        self.revision += 1;
        if was_active && let Some(fallback) = fallback {
            self.select_checkout(&fallback);
        }
        Ok(())
    }

    pub fn persistent_state(&self) -> NavigationState {
        let mut archived_checkout_ids: Vec<_> = self.archived.iter().cloned().collect();
        archived_checkout_ids.sort();
        NavigationState {
            roots: self.repos.iter().map(|repo| repo.root.clone()).collect(),
            archived_checkout_ids,
            active_checkout_id: self.active_checkout.clone(),
            sidebar_width: self.sidebar_width,
            panel_width: self.panel_width,
            column_sidebar_share: self.column_sidebar_share,
            review_storage: self.review_storage,
            viewed_diffs: self.viewed_diffs.clone(),
            panel_layout: self.panel_layout,
        }
    }
}

pub(crate) fn checkout_title(repo: &Repo, checkout: &Checkout) -> String {
    checkout.branch.clone().unwrap_or_else(|| {
        if repo.kind == RepoKind::Plain {
            repo.name.clone()
        } else if checkout.is_primary {
            "Base".into()
        } else {
            checkout.path.clone()
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForegroundProgram {
    Pi,
}

pub(crate) fn foreground_program(app: Option<&str>) -> Option<ForegroundProgram> {
    app.filter(|app| muster_core::pi::is_pi(app))
        .map(|_| ForegroundProgram::Pi)
}

pub(crate) fn session_title(name: &str, app: Option<&str>) -> String {
    // The name the operating system gives is the program's own, and a row that
    // said `pi` where the program says `Pi` would be the only place in the
    // panel that spells a name differently from the thing it names.
    if foreground_program(app) == Some(ForegroundProgram::Pi) {
        return "Pi".into();
    }
    app.map(str::to_owned).unwrap_or_else(|| name.into())
}

/// Where a repository lives, in the form the panel has room for.
///
/// A path of one or two segments is drawn whole; a longer one gives up whole
/// segments from the front rather than characters from the end. A path cut at
/// its tail loses the part that says which repository this is — `…/Tra…` names
/// nothing at all where `…/Marvis` still does — so the ellipsis in front only
/// ever appears where a segment really was dropped.
#[cfg(test)]
pub(crate) fn path_head_tail(root: &Path) -> String {
    let path = root.to_string_lossy();
    let segments = path
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if segments.len() > 2 {
        format!("\u{2026}/{}", segments[segments.len() - 2..].join("/"))
    } else {
        path.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muster_core::workspace::{SessionStatus, SessionType};
    use tempfile::tempdir;

    fn fixture() -> (tempfile::TempDir, Navigation, String) {
        let dir = tempdir().unwrap();
        let repo = Repo::plain(dir.path(), "now").unwrap();
        let id = repo.checkouts[0].id.clone();
        let mut nav = Navigation::new();
        nav.merge(
            OpenedDirectory {
                repo,
                checkout_id: id.clone(),
            },
            true,
        );
        (dir, nav, id)
    }
    fn session(id: &str, checkout_id: &str) -> Session {
        Session {
            id: id.into(),
            checkout_id: checkout_id.into(),
            name: "sh".into(),
            created_at: "now".into(),
            session_type: SessionType::Shell,
            status: SessionStatus::Active,
        }
    }

    /// A workdir added to the panel, and the identity it is known by.
    fn extra_workdir(nav: &mut Navigation) -> String {
        let repo = Repo::plain(tempdir().unwrap().path(), "now").unwrap();
        let id = repo.checkouts[0].id.clone();
        nav.merge(
            OpenedDirectory {
                repo,
                checkout_id: id.clone(),
            },
            false,
        );
        nav.repos.last().unwrap().id.clone()
    }

    fn panel_order(nav: &Navigation) -> Vec<String> {
        nav.repos.iter().map(|repo| repo.id.clone()).collect()
    }

    #[test]
    fn discovery_reports_visible_changes_but_not_a_fresh_timestamp() {
        let (_dir, mut nav, id) = fixture();
        let mut repo = nav.repos[0].clone();
        nav.repos[0].checkouts[0]
            .sessions
            .push(session("shell", &id));
        repo.last_opened_at = "later".into();
        assert!(!nav.merge_repo(repo.clone()));
        assert_eq!(nav.repos[0].last_opened_at, "later");
        assert_eq!(nav.repos[0].checkouts[0].sessions.len(), 1);
        repo.checkouts[0].branch = Some("topic".into());
        assert!(nav.merge_repo(repo.clone()));
        assert!(!nav.merge_repo(repo.clone()));
        repo.checkouts.clear();
        assert!(nav.merge_repo(repo.clone()));
        assert!(!nav.merge_repo(repo));
    }

    #[test]
    fn the_persisted_shape_comes_back_to_the_window() {
        let mut nav = Navigation::new();
        let state = NavigationState {
            sidebar_width: 300.,
            panel_width: 360.,
            column_sidebar_share: 0.35,
            panel_layout: PanelLayout::Below,
            ..NavigationState::default()
        };
        nav.restore(&state);
        assert_eq!(nav.sidebar_width, 300.);
        assert_eq!(nav.panel_width, 360.);
        assert_eq!(nav.column_sidebar_share, 0.35);
        assert_eq!(nav.panel_layout, PanelLayout::Below);
        // And the window writes the same shape back.
        assert_eq!(nav.persistent_state().panel_width, 360.);
        assert_eq!(nav.persistent_state().column_sidebar_share, 0.35);
    }

    #[test]
    fn a_workdir_moves_to_another_place_in_the_panel() {
        let (_dir, mut nav, home) = fixture();
        nav.home = Some(home.clone());
        let first = nav.repos[0].id.clone();
        let second = extra_workdir(&mut nav);
        let third = extra_workdir(&mut nav);
        assert_eq!(
            panel_order(&nav),
            vec![first.clone(), second.clone(), third.clone()]
        );

        // The last workdir lands above the one before it.
        nav.move_repo(&third, 1).unwrap();
        assert_eq!(
            panel_order(&nav),
            vec![first.clone(), third.clone(), second.clone()]
        );

        // And it can go back to the end of the panel.
        nav.move_repo(&third, 2).unwrap();
        assert_eq!(
            panel_order(&nav),
            vec![first.clone(), second.clone(), third.clone()]
        );
    }

    #[test]
    fn the_home_workdir_is_where_the_panel_starts() {
        let (_dir, mut nav, home) = fixture();
        nav.home = Some(home.clone());
        let first = nav.repos[0].id.clone();
        let second = extra_workdir(&mut nav);
        assert_eq!(nav.home_index(), Some(0));

        // The home workdir does not move.
        assert!(nav.move_repo(&first, 1).is_err());
        assert_eq!(panel_order(&nav), vec![first.clone(), second.clone()]);

        // And nothing is put above it.
        assert!(nav.move_repo(&second, 0).is_err());
        assert_eq!(panel_order(&nav), vec![first.clone(), second.clone()]);
    }

    #[test]
    fn a_workdir_dropped_on_a_boundary_takes_its_place() {
        let (_dir, mut nav, home) = fixture();
        nav.home = Some(home.clone());
        let first = nav.repos[0].id.clone();
        let second = extra_workdir(&mut nav);
        let third = extra_workdir(&mut nav);

        // The boundary is the number of workdirs that stay above it: the
        // workdir lands before the one that is drawn there.
        assert_eq!(nav.workdir_slot(&third, 1), Some(1));
        assert_eq!(nav.workdir_slot(&second, 3), Some(2));

        // A boundary that moves nothing is not a drop: the workdir is
        // already there.
        assert_eq!(nav.workdir_slot(&third, 2), None);
        assert_eq!(nav.workdir_slot(&second, 2), None);

        // And nothing is put above the home workdir.
        assert_eq!(nav.workdir_slot(&second, 0), None);
        assert_eq!(nav.workdir_slot(&first, 1), None);

        nav.move_repo(&third, nav.workdir_slot(&third, 1).unwrap())
            .unwrap();
        assert_eq!(
            panel_order(&nav),
            vec![first.clone(), third.clone(), second.clone()]
        );
    }

    #[test]
    fn the_panel_order_is_the_order_the_workspace_file_keeps() {
        let (_dir, mut nav, home) = fixture();
        nav.home = Some(home.clone());
        let first = nav.repos[0].id.clone();
        let second = extra_workdir(&mut nav);
        let third = extra_workdir(&mut nav);
        let before = nav.persistent_state().roots;
        nav.move_repo(&third, 1).unwrap();

        // The file keeps the workdirs in the order they are drawn in, so the
        // next launch draws them where they were left.
        let after = nav.persistent_state().roots;
        assert_eq!(after.len(), 3);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1], before[2]);
        assert_eq!(after[2], before[1]);
        assert_eq!(
            panel_order(&nav),
            vec![first.clone(), third.clone(), second.clone()]
        );
    }
    #[test]
    fn restored_checkout_overrides_launch_selection_only_when_available() {
        let (_dir, mut nav, launch) = fixture();
        let mut saved = nav.repos[0].checkouts[0].clone();
        saved.id = "checkout:/saved".into();
        saved.path = "/saved".into();
        saved.canonical_path = saved.path.clone();
        saved.is_primary = false;
        nav.repos[0].checkouts.push(saved.clone());

        assert!(nav.select_checkout(&launch));
        assert!(nav.restore_active_checkout(Some(&saved.id)));
        assert_eq!(nav.active_checkout.as_deref(), Some(saved.id.as_str()));

        nav.repos[0].checkouts[1].is_missing = true;
        assert!(nav.select_checkout(&launch));
        assert!(!nav.restore_active_checkout(Some(&saved.id)));
        assert_eq!(nav.active_checkout.as_deref(), Some(launch.as_str()));

        nav.repos[0].checkouts[1].is_missing = false;
        nav.archived.insert(saved.id.clone());
        assert!(nav.select_checkout(&launch));
        assert!(!nav.restore_active_checkout(Some(&saved.id)));
        assert_eq!(nav.active_checkout.as_deref(), Some(launch.as_str()));
    }

    #[test]
    fn dismissing_one_missing_checkout_hides_only_it_and_selects_primary() {
        let (_dir, mut nav, primary) = fixture();
        nav.repos[0].kind = RepoKind::Git;
        let mut stale = nav.repos[0].checkouts[0].clone();
        stale.id = "checkout:/stale".into();
        stale.path = "/stale".into();
        stale.canonical_path = stale.path.clone();
        stale.branch = Some("stale".into());
        stale.is_primary = false;
        stale.is_missing = true;
        let mut sibling = stale.clone();
        sibling.id = "checkout:/sibling".into();
        sibling.path = "/sibling".into();
        sibling.canonical_path = sibling.path.clone();
        sibling.branch = Some("sibling".into());
        nav.repos[0]
            .checkouts
            .extend([stale.clone(), sibling.clone()]);
        nav.active_checkout = Some(stale.id.clone());

        nav.dismiss_missing_checkout(&stale.id).unwrap();
        assert!(nav.archived.contains(&stale.id));
        assert_eq!(
            nav.checkout(&stale.id).unwrap().branch.as_deref(),
            Some("stale")
        );
        assert!(!nav.archived.contains(&sibling.id));
        assert_eq!(
            nav.checkout(&sibling.id).unwrap().branch.as_deref(),
            Some("sibling")
        );
        assert_eq!(nav.active_checkout.as_deref(), Some(primary.as_str()));
        assert_eq!(
            nav.persistent_state().archived_checkout_ids,
            vec![stale.id.clone()]
        );
    }

    #[test]
    fn a_missing_checkout_cannot_be_hidden_if_home_primary_or_has_terminal_activity() {
        let (_dir, mut nav, primary) = fixture();
        nav.repos[0].kind = RepoKind::Git;
        let mut checkout = nav.repos[0].checkouts[0].clone();
        checkout.id = "checkout:/missing".into();
        checkout.path = "/missing".into();
        checkout.canonical_path = checkout.path.clone();
        checkout.branch = Some("missing".into());
        checkout.is_primary = false;
        checkout.is_missing = true;
        nav.repos[0].checkouts.push(checkout.clone());

        nav.home = Some(checkout.id.clone());
        assert!(nav.dismiss_missing_checkout(&checkout.id).is_err());
        nav.home = None;
        nav.repos[0].checkouts[1]
            .sessions
            .push(session("session", &checkout.id));
        assert!(nav.dismiss_missing_checkout(&checkout.id).is_err());
        nav.repos[0].checkouts[1].sessions.clear();
        nav.pending.insert("pending".into(), checkout.id.clone());
        assert!(nav.dismiss_missing_checkout(&checkout.id).is_err());
        nav.pending.clear();
        nav.repos[0].checkouts[1].is_primary = true;
        assert!(nav.dismiss_missing_checkout(&checkout.id).is_err());

        assert_eq!(nav.active_checkout.as_deref(), Some(primary.as_str()));
        assert!(!nav.archived.contains(&checkout.id));
        assert!(nav.checkout(&checkout.id).is_some());
    }

    #[test]
    fn removing_a_git_worktree_forgets_only_its_row_and_selects_primary() {
        let (_dir, mut nav, primary) = fixture();
        nav.repos[0].kind = RepoKind::Git;
        let mut removed = nav.checkout(&primary).unwrap().clone();
        removed.id = "checkout:/removed".into();
        removed.path = "/removed".into();
        removed.canonical_path = removed.path.clone();
        removed.is_primary = false;
        let mut sibling = removed.clone();
        sibling.id = "checkout:/sibling".into();
        sibling.path = "/sibling".into();
        sibling.canonical_path = sibling.path.clone();
        nav.repos[0]
            .checkouts
            .extend([removed.clone(), sibling.clone()]);
        nav.active_checkout = Some(removed.id.clone());
        nav.archived.insert(removed.id.clone());

        nav.forget_removed_worktree(&removed.id).unwrap();

        assert!(nav.checkout(&removed.id).is_none());
        assert!(nav.checkout(&sibling.id).is_some());
        assert!(!nav.archived.contains(&removed.id));
        assert_eq!(nav.active_checkout.as_deref(), Some(primary.as_str()));
    }

    #[test]
    fn a_worktree_cannot_be_forgotten_if_it_is_home_or_owns_terminal_activity() {
        let (_dir, mut nav, primary) = fixture();
        nav.repos[0].kind = RepoKind::Git;
        let mut checkout = nav.checkout(&primary).unwrap().clone();
        checkout.id = "checkout:/worktree".into();
        checkout.path = "/worktree".into();
        checkout.canonical_path = checkout.path.clone();
        checkout.is_primary = false;
        nav.repos[0].checkouts.push(checkout.clone());

        nav.home = Some(checkout.id.clone());
        assert!(nav.forget_removed_worktree(&checkout.id).is_err());
        nav.home = None;
        nav.repos[0].checkouts[1]
            .sessions
            .push(session("session", &checkout.id));
        assert!(nav.forget_removed_worktree(&checkout.id).is_err());
        nav.repos[0].checkouts[1].sessions.clear();
        nav.pending.insert("pending".into(), checkout.id.clone());
        assert!(nav.forget_removed_worktree(&checkout.id).is_err());
        nav.pending.clear();
        assert!(nav.forget_removed_worktree(&primary).is_err());
        assert!(nav.checkout(&checkout.id).is_some());
    }

    #[test]
    fn preview_slots_are_scoped_to_kind_and_checkout_and_preserve_order() {
        let (_dir, mut nav, id) = fixture();
        let pin = |checkout: &str, kind, path: &str| ViewPin {
            checkout_id: checkout.into(),
            kind,
            path: Some(path.into()),
        };
        let a = pin(&id, ViewKind::Preview, "a");
        let b = pin(&id, ViewKind::Preview, "b");
        let diff = pin(&id, ViewKind::Diff, "a");
        let other = pin("other", ViewKind::Preview, "a");
        assert!(nav.preview_view(a.clone()).is_none());
        nav.add_session(session("shell", &id), None);
        assert!(nav.preview_view(diff.clone()).is_none());
        assert!(nav.preview_view(other.clone()).is_none());
        assert!(nav.preview_view(b.clone()).is_some_and(|old| old == a));
        assert_eq!(
            nav.views_in(&id).map(|(n, _)| n).collect::<Vec<_>>(),
            [0, 1]
        );
        nav.pin_view(b.clone());
        assert!(nav.preview_view(a.clone()).is_none());
        assert!(nav.preview_view(b.clone()).is_none());
        assert!(!nav.is_preview(&b));
        for pin in [a, diff, other] {
            assert!(nav.is_preview(&pin));
        }
        assert_eq!(nav.views_in(&id).count(), 3);
    }

    #[test]
    fn view_order_tracks_terminal_requests_not_completion_or_selection() {
        let (_dir, mut nav, id) = fixture();
        let pin = |kind| ViewPin {
            checkout_id: id.clone(),
            kind,
            path: Some("same.rs".into()),
        };
        nav.add_session(session("one", &id), None);
        nav.pin_view(pin(ViewKind::Diff));
        nav.reserve_terminal("two", &id);
        nav.pin_view(pin(ViewKind::Preview));
        nav.reserve_terminal("three", &id);
        nav.add_session(session("three", &id), None);
        nav.finish_terminal_request("three");
        nav.add_session(session("two", &id), None);
        nav.finish_terminal_request("two");
        nav.select_session("one");
        nav.pin_view(pin(ViewKind::Diff));
        assert_eq!(
            nav.checkout(&id)
                .unwrap()
                .sessions
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
        let slots = |nav: &Navigation| nav.views_in(&id).map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(slots(&nav), [1, 2]);
        nav.remove_session("one");
        assert_eq!(slots(&nav), [0, 1]);
        nav.reserve_terminal("failed", &id);
        nav.pin_view(ViewPin {
            checkout_id: id.clone(),
            kind: ViewKind::Diff,
            path: None,
        });
        nav.finish_terminal_request("failed");
        assert_eq!(slots(&nav), [0, 1, 2]);
    }

    #[test]
    fn drop_slots_preserve_view_and_pending_launch_order_in_both_directions() {
        let (_dir, mut nav, id) = fixture();
        let pin = |kind| ViewPin {
            checkout_id: id.clone(),
            kind,
            path: Some("same.rs".into()),
        };
        nav.add_session(session("one", &id), None);
        nav.pin_view(pin(ViewKind::Preview));
        nav.add_session(session("two", &id), None);
        nav.reserve_terminal("pending", &id);
        nav.pin_view(pin(ViewKind::Diff));
        nav.add_session(session("three", &id), None);
        let slots = |nav: &Navigation| nav.views_in(&id).map(|(n, _)| n).collect::<Vec<_>>();

        nav.move_session("one", &id, 1).unwrap();
        assert_eq!(slots(&nav), [1, 3]);
        assert!(nav.pending_slot(&id, 2));
        nav.move_drop_slot(&id, 0, 1, DropEdge::BeforeNext);
        assert_eq!(slots(&nav), [0, 2]);
        assert!(nav.pending_slot(&id, 1));

        nav.move_session("one", &id, 0).unwrap();
        nav.move_drop_slot(&id, 1, 0, DropEdge::BeforeNext);
        assert_eq!(slots(&nav), [0, 3]);
        assert!(nav.pending_slot(&id, 2));
    }

    #[test]
    fn checkout_selection_does_not_create_terminals() {
        let (_dir, mut nav, id) = fixture();
        nav.select_checkout(&id);
        assert!(nav.checkout(&id).unwrap().sessions.is_empty());
        assert_eq!(nav.active_session, None);
    }
    #[test]
    fn failed_start_preserves_the_selected_session_and_revision() {
        let (_dir, mut nav, id) = fixture();
        assert!(nav.add_session(session("one", &id), Some(nav.revision)));
        let revision = nav.revision;
        let result = nav.try_add_session(session("failed", &id), Some(revision), || {
            Err::<(), _>("failed")
        });
        assert_eq!(result, Err("failed"));
        assert!(nav.session("failed").is_none());
        assert_eq!(nav.active_session.as_deref(), Some("one"));
        assert_eq!(nav.revision, revision);
    }

    #[test]
    fn archived_destination_never_starts_the_shell() {
        let (_dir, mut nav, id) = fixture();
        nav.archived.insert(id.clone());
        let result = nav.try_add_session(session("late", &id), None, || {
            Err::<(), _>("unexpected start")
        });
        assert_eq!(result, Ok(None));
        assert!(nav.session("late").is_none());
    }

    #[test]
    fn stale_creation_does_not_steal_newer_navigation() {
        let (_dir, mut nav, id) = fixture();
        let revision = nav.revision;
        nav.select_checkout(&id);
        assert!(nav.add_session(session("one", &id), Some(revision)));
        assert_eq!(nav.active_session, None);
        assert_eq!(nav.checkout(&id).unwrap().sessions.len(), 1);
    }
    #[test]
    fn refresh_preserves_order_session_and_selection() {
        let (_dir, mut nav, id) = fixture();
        nav.add_session(session("one", &id), Some(nav.revision));
        nav.add_session(session("two", &id), Some(nav.revision));
        let mut repo = nav.repos[0].clone();
        repo.checkouts[0].sessions.clear();
        let revision = nav.revision;
        nav.merge(
            OpenedDirectory {
                repo,
                checkout_id: id.clone(),
            },
            false,
        );
        assert_eq!(nav.active_session.as_deref(), Some("two"));
        assert_eq!(nav.revision, revision);
        assert_eq!(
            nav.checkout(&id)
                .unwrap()
                .sessions
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["one", "two"]
        );
    }
    #[test]
    fn rename_is_validated_and_targets_identity() {
        let (_dir, mut nav, id) = fixture();
        nav.add_session(session("one", &id), Some(nav.revision));
        nav.rename("one", "  named  ").unwrap();
        assert_eq!(nav.session("one").unwrap().name, "named");
        for invalid in ["", "\ncontrol", &"x".repeat(61)] {
            assert!(nav.rename("one", invalid).is_err());
        }
        assert_eq!(nav.session("one").unwrap().name, "named");
    }
    #[test]
    fn reorder_and_close_use_drawn_order() {
        let (_dir, mut nav, id) = fixture();
        nav.add_session(session("one", &id), Some(nav.revision));
        nav.add_session(session("two", &id), Some(nav.revision));
        nav.move_session("two", &id, 0).unwrap();
        assert_eq!(nav.checkout(&id).unwrap().sessions[0].id, "two");
        nav.remove_session("two");
        assert_eq!(nav.active_session.as_deref(), Some("one"));
    }
    #[test]
    fn reordering_preserves_selection_and_navigation_revision() {
        let (_dir, mut nav, id) = fixture();
        nav.add_session(session("one", &id), Some(nav.revision));
        nav.add_session(session("two", &id), Some(nav.revision));
        let revision = nav.revision;
        let selection = nav.selected_by_checkout.clone();
        nav.move_session("one", &id, usize::MAX).unwrap();
        assert_eq!(nav.active_session.as_deref(), Some("two"));
        assert_eq!(nav.selected_by_checkout, selection);
        assert_eq!(nav.revision, revision);
        assert_eq!(nav.checkout(&id).unwrap().sessions[1].id, "one");

        nav.move_session("two", &id, 1).unwrap();
        assert_eq!(nav.active_session.as_deref(), Some("two"));
        assert_eq!(nav.selected_by_checkout, selection);
        assert_eq!(nav.revision, revision);

        let other = Repo::plain(tempdir().unwrap().path(), "now").unwrap();
        let other_id = other.checkouts[0].id.clone();
        nav.merge(
            OpenedDirectory {
                repo: other,
                checkout_id: other_id.clone(),
            },
            true,
        );
        let revision = nav.revision;
        nav.move_session("one", &id, 0).unwrap();
        assert_eq!(nav.active_checkout.as_deref(), Some(other_id.as_str()));
        assert_eq!(nav.active_session, None);
        assert_eq!(nav.selected_by_checkout, selection);
        assert_eq!(nav.revision, revision);
    }

    #[test]
    fn archiving_the_active_worktree_returns_to_its_available_root() {
        let (_dir, mut nav, primary) = fixture();
        nav.repos[0].kind = RepoKind::Git;
        let mut worktree = nav.repos[0].checkouts[0].clone();
        worktree.id = "checkout:/worktree".into();
        worktree.is_primary = false;
        nav.repos[0].checkouts.push(worktree.clone());
        assert!(nav.select_checkout(&worktree.id));
        nav.archive(&worktree.id).unwrap();
        assert_eq!(nav.active_checkout.as_deref(), Some(primary.as_str()));
        assert_eq!(nav.active_session, None);
        assert!(nav.archived.contains(&worktree.id));

        nav.archived.remove(&worktree.id);
        assert!(nav.select_checkout(&worktree.id));
        nav.repos[0].checkouts[0].is_missing = true;
        nav.archive(&worktree.id).unwrap();
        assert_eq!(nav.active_checkout, None);
    }

    #[test]
    fn process_identity_gates_the_title_and_program_icon() {
        assert_eq!(session_title("renamed", None), "renamed");
        assert_eq!(session_title("sh", Some("nvim")), "nvim");
        assert_eq!(foreground_program(Some("pi")), Some(ForegroundProgram::Pi));
        assert_eq!(foreground_program(Some("Pi")), Some(ForegroundProgram::Pi));
        assert_eq!(foreground_program(Some("bash")), None);
        assert_eq!(session_title("sh", Some("pi")), "Pi");
    }
    #[test]
    fn a_header_path_gives_up_segments_and_not_its_tail() {
        // A short path is drawn whole: an ellipsis in front of a path that was
        // not elided is a claim the row cannot back up.
        assert_eq!(
            path_head_tail(Path::new("/Users/matiasmarani")),
            "/Users/matiasmarani"
        );
        // A longer one keeps the end, because the end is what says which
        // repository this is.
        assert_eq!(
            path_head_tail(Path::new("/Users/matiasmarani/Trabajo")),
            "\u{2026}/matiasmarani/Trabajo"
        );
        assert_eq!(
            path_head_tail(Path::new("/Users/matiasmarani/Trabajo/Marvis")),
            "\u{2026}/Trabajo/Marvis"
        );
        assert_eq!(path_head_tail(Path::new("/")), "/");
    }
    #[test]
    fn folds_and_hidden_panels_do_not_change_navigation_or_sessions() {
        let (_dir, mut nav, id) = fixture();
        nav.add_session(session("one", &id), Some(nav.revision));
        nav.folded_checkouts.insert(id.clone());
        nav.folded_repos.insert(nav.repos[0].id.clone());
        nav.panels_visible = false;
        assert_eq!(nav.active_session.as_deref(), Some("one"));
        assert_eq!(nav.checkout(&id).unwrap().sessions.len(), 1);
        assert_eq!(nav.persistent_state().sidebar_width, 240.);
    }
}
