use super::{Checkbox, Sizable, ToggleDiffFile};
use crate::app::TerminalWindow;
use gpui_kit::{App, Context, Styled};
use muster_core::navigation::ViewedDiff;
use std::collections::HashSet;

type FileKey = (String, String);

impl ToggleDiffFile {
    pub(super) fn viewed_checkbox(&self, copy: &str, cx: &App) -> Checkbox {
        let key = (self.checkout.clone(), self.path.clone());
        let weak = self.weak.clone();
        let (checked, visible) = weak.upgrade().map_or_else(Default::default, |view| {
            let app = view.read(cx);
            let checked =
                app.diff_pane.pending_viewed.contains(&key) || app.viewed_index(&key).is_some();
            let visible = app
                .files_panel
                .git_diff
                .get(&key)
                .map(|diff| diff.revision.clone());
            (checked, visible)
        });
        Checkbox::new(format!("diff-{copy}viewed-{}", self.path))
            .xsmall()
            .flex_shrink_0()
            .label("Viewed")
            .accessibility_label(format!("Viewed: {}", self.path))
            .checked(checked)
            .on_change(move |checked, _, cx| {
                cx.stop_propagation();
                let _ = weak.update(cx, |app, cx| {
                    app.set_viewed(&key, *checked, visible.as_deref(), cx)
                });
            })
    }
}

impl TerminalWindow {
    pub(crate) fn viewed_index(&self, key: &FileKey) -> Option<usize> {
        self.navigation.viewed_diffs.iter().position(|mark| {
            mark.checkout_id == key.0
                && mark.origin == self.diff_pane.diff_origin
                && mark.path == key.1
        })
    }

    fn set_viewed(
        &mut self,
        key: &FileKey,
        checked: bool,
        visible: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self
            .files_panel
            .git_status
            .get(&key.0)
            .is_none_or(|status| status.requested_origin != self.diff_pane.diff_origin)
            || checked
                == (self.diff_pane.pending_viewed.contains(key) || self.viewed_index(key).is_some())
        {
            return;
        }
        if !checked {
            self.diff_pane.pending_viewed.remove(key);
            if let Some(index) = self.viewed_index(key) {
                self.navigation.viewed_diffs.swap_remove(index);
                self.persist();
            }
            self.expand_diff_file(&key.0, &key.1, cx);
        } else if let Some(revision) = visible {
            // A refresh may have finished between rendering this header and the click.
            if self
                .files_panel
                .git_diff
                .get(key)
                .is_none_or(|diff| diff.revision != revision)
                || self.files_panel.git_diff_errors.contains_key(key)
            {
                return;
            }
            if self.record_viewed(key, revision, cx) {
                // Keep any refresh token: its answer must invalidate a changed revision.
                self.diff_pane.expanded_diffs.remove(key);
                self.files_panel.git_diff.remove(key);
                self.files_panel.diff_images.remove(key);
            }
        } else if !self.diff_pane.expanded_diffs.contains(key)
            && !self.files_panel.git_diff.contains_key(key)
        {
            // A folded row has no cached patch. Bind the click to the existing
            // bounded read, without opening the file or inventing a revision.
            self.diff_pane.pending_viewed.insert(key.clone());
            self.request_file_diff(&key.0, &key.1, cx);
            if !self.files_panel.git_diff_request.contains_key(key) {
                self.diff_pane.pending_viewed.remove(key);
                self.push_error("Could not load the diff to mark it viewed.", cx);
            }
        }
        cx.notify();
    }

    fn record_viewed(&mut self, key: &FileKey, revision: &str, cx: &mut Context<Self>) -> bool {
        if revision.is_empty() {
            self.push_error("This diff is too large to identify its revision.", cx);
            return false;
        }
        self.navigation.viewed_diffs.push(ViewedDiff {
            checkout_id: key.0.clone(),
            origin: self.diff_pane.diff_origin.clone(),
            path: key.1.clone(),
            revision: revision.to_owned(),
        });
        self.persist();
        true
    }

    pub(crate) fn prune_viewed(&mut self, checkout: &str, paths: &HashSet<&str>) {
        self.diff_pane
            .pending_viewed
            .retain(|(id, path)| id != checkout || paths.contains(path.as_str()));
        self.diff_pane
            .verify_viewed
            .retain(|(id, path)| id != checkout || paths.contains(path.as_str()));
        let marks = &mut self.navigation.viewed_diffs;
        let before = marks.len();
        marks.retain(|mark| {
            mark.checkout_id != checkout
                || mark.origin != self.diff_pane.diff_origin
                || paths.contains(mark.path.as_str())
        });
        if marks.len() != before {
            self.persist();
        }
    }

    /// Status and line counts cannot distinguish two edits of the same size.
    pub(crate) fn refresh_viewed(&mut self, checkout: &str) {
        let queue = &mut self.diff_pane.verify_viewed;
        queue.retain(|(id, _)| id == checkout);
        let queued: HashSet<_> = queue.iter().cloned().collect();
        queue.extend(
            self.navigation
                .viewed_diffs
                .iter()
                .filter(|mark| {
                    mark.checkout_id == checkout && mark.origin == self.diff_pane.diff_origin
                })
                .map(|mark| (mark.checkout_id.clone(), mark.path.clone()))
                .filter(|key| {
                    !self.diff_pane.expanded_diffs.contains(key)
                        && !self.files_panel.git_diff_request.contains_key(key)
                        && !queued.contains(key)
                }),
        );
    }

    /// Only a current request can settle a mark. Keep the patch only if the
    /// reader opened it while the revision was being checked.
    pub(crate) fn accept_viewed_revision(
        &mut self,
        key: &FileKey,
        revision: Result<&str, &str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.diff_pane.pending_viewed.remove(key) {
            match revision {
                Ok(revision) => {
                    self.record_viewed(key, revision, cx);
                }
                Err(error) => {
                    self.push_error(format!("Could not mark {} viewed: {error}", key.1), cx)
                }
            }
        } else if let Some(index) = self.viewed_index(key) {
            if revision.is_ok_and(|value| value != self.navigation.viewed_diffs[index].revision) {
                self.navigation.viewed_diffs.swap_remove(index);
                self.persist();
            }
        } else {
            return true;
        }
        self.diff_pane.expanded_diffs.contains(key)
            || self
                .diff_pane
                .open_diff
                .as_ref()
                .is_some_and(|(id, path)| id == &key.0 && path.as_ref() == Some(&key.1))
    }
}
