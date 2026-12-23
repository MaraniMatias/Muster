//! Creating a worktree, and taking one away.
//!
//! Two dialogs over the same subject: a worktree that does not exist yet, and
//! one that does. They share their shape because they share their hazard — Git
//! cannot be rolled back once it has been asked — so both refuse to close while
//! their mutation is running, and both say what is about to happen before they
//! do it.
//!
//! A draft is the dialog's own state: the fields it is asking about, what Git
//! has answered so far, and the failure that keeps it open. It is not a
//! worktree and not a checkout; it is the conversation, and it is discarded
//! whole when the conversation ends.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    dialog::{Dialog, DialogFooter},
    input::{Input, InputState},
    Disableable, Icon,
};
use gpui_kit::{
    div, prelude::FluentBuilder, px, relative, AnyElement, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt,
};
use muster_core::navigation::WorktreeRemovalInfo;
use muster_core::workspace::{Repo, RepoKind};

use crate::app::{TerminalWindow, MONO_FONT_FAMILY};
use crate::theme::{compact, Roles};
use crate::tooltip::RestingTooltip;

/// The one worktree this window is removing, if it is removing one.
pub(crate) struct WorktreeRemovalDraft {
    pub(crate) request_id: u64,
    pub(crate) repo_id: String,
    pub(crate) checkout_id: String,
    pub(crate) info: Option<WorktreeRemovalInfo>,
    pub(crate) loading: bool,
    pub(crate) busy: bool,
    pub(crate) dirty_confirmed: bool,
    pub(crate) unmerged_confirmed: bool,
    pub(crate) delete_branch: bool,
    pub(crate) error: Option<String>,
}

/// The one worktree this window is creating, if it is creating one.
///
/// Its own struct rather than a field soup because the dialog is a modal
/// conversation: the three inputs, whether the branch is still the suggestion,
/// what Git answered about the starting point, and the failure that keeps the
/// dialog open. The mutation runs on a worker and cannot be rolled back, so
/// `busy` also refuses the dialog's own Cancel.
pub(crate) struct WorktreeDraft {
    pub(crate) request_id: u64,
    pub(crate) repo_id: String,
    pub(crate) task: Entity<InputState>,
    pub(crate) branch: Entity<InputState>,
    /// The branch this worktree starts from, prefilled when Git named one.
    ///
    /// Not optional because a repository whose default branch Git will not
    /// guess is ordinary enough to meet on the first run, and the answer to
    /// that is a field to fill rather than a dead dialog. It is also the only
    /// answer creation uses: a field the person cleared is a starting point
    /// they refused, and a second, remembered answer would quietly override it.
    pub(crate) base: Entity<InputState>,
    /// Where worktrees of this repository go, once Git has answered.
    pub(crate) location: Option<PathBuf>,
    pub(crate) branch_edited: bool,
    /// Set while the task name is rewriting the branch, so a programmatic
    /// value is not read back as the person having taken the branch over.
    pub(crate) syncing_branch: bool,
    pub(crate) loading_defaults: bool,
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

pub(crate) fn escape_git_path(path: &str) -> String {
    path.chars()
        .map(|character| {
            if character.is_control() {
                character.escape_default().to_string()
            } else {
                character.to_string()
            }
        })
        .collect()
}

/// The one line that says a worktree holds submodules, and what goes with them.
///
/// A submodule is another repository, checked out inside the worktree, and
/// Git keeps a clone of it beside the worktree. Deleting the worktree takes
/// the checkout with the directory and the clone with the registration, so
/// the person is told what is in there before they are asked to delete it.
pub(crate) fn submodule_removal_note(submodules: &[String]) -> Option<String> {
    match submodules {
        [] => None,
        [one] => Some(format!(
            "This worktree holds a submodule ({one}). Its checkout goes with it."
        )),
        many => Some(format!(
            "This worktree holds submodules ({}). Their checkouts go with it.",
            many.join(", ")
        )),
    }
}

/// Close a worktree dialog only when its non-cancellable Git mutation is idle.
pub(crate) fn close_worktree_dialog(app: &mut TerminalWindow, cx: &mut Context<TerminalWindow>) {
    if let Some(draft) = app.dialogs.worktree.as_mut() {
        if draft.busy {
            draft.error =
                Some("This worktree is still being created. Wait for it to finish.".into());
        } else {
            app.dialogs.worktree = None;
        }
    } else if let Some(draft) = app.dialogs.worktree_removal.as_mut() {
        if draft.busy {
            draft.error = Some("Worktree deletion is in progress. Wait for Git to finish.".into());
        } else {
            app.dialogs.worktree_removal = None;
        }
    }
    cx.notify();
}

fn repository_identity(repo: &Repo, roles: Roles) -> impl IntoElement + use<> {
    let name = escape_git_path(&repo.name);
    let root = escape_git_path(&repo.root);
    let tooltip = match repo
        .checkouts
        .iter()
        .find(|item| item.is_primary)
        .and_then(|item| item.branch.as_deref())
    {
        Some(branch) => format!("{name} · Primary branch: {branch}"),
        None => name.clone(),
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            Icon::new(IconName::Folder)
                .size(px(compact::ICON))
                .text_color(roles.accent),
        )
        .child(
            div()
                .id("worktree-repo")
                .test_support()
                .max_w(relative(0.45))
                .min_w_0()
                .truncate()
                .text_size(px(compact::ROW_TEXT_PX))
                .font_weight(FontWeight::SEMIBOLD)
                .aria_label(name.clone())
                .child(name)
                .resting_tooltip(tooltip),
        )
        .child(
            div()
                .id("worktree-root")
                .test_support()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ellipsis_start()
                .text_xs()
                .text_color(roles.text_muted)
                .aria_label(root.clone())
                .child(root.clone())
                .resting_tooltip(root),
        )
}

fn worktree_path(id: &'static str, path: &str) -> impl IntoElement + use<> {
    let label = escape_git_path(path);
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .truncate()
        .text_ellipsis_start()
        .font_family(MONO_FONT_FAMILY)
        .text_xs()
        .aria_label(label.clone())
        .child(label.clone())
        .resting_tooltip(label)
}

// Dialog scrolls its children, not its footer. Keep failures in sight even
// after scrolling through a long removal preview, without displacing actions.
fn worktree_footer(
    roles: Roles,
    error: Option<&str>,
    status: Option<&'static str>,
    actions: DialogFooter,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .border_t_1()
        .border_color(roles.border)
        .pt_3()
        .when_some(error, |footer, error| {
            footer.child(
                div()
                    .id("worktree-error")
                    .test_support()
                    .role(gpui_kit::Role::Alert)
                    .flex_none()
                    .min_w_0()
                    .max_h(px(64.))
                    .overflow_y_scroll()
                    .text_xs()
                    .text_color(roles.status.danger_text)
                    .aria_label(error.to_owned())
                    .child(error.to_owned()),
            )
        })
        .when_some(status, |footer, status| {
            footer.child(div().text_xs().text_color(roles.text_muted).child(status))
        })
        .child(actions)
}

impl TerminalWindow {
    pub(crate) fn worktree_dialog(
        &self,
        draft: &WorktreeDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let task_name = draft.task.read(cx).value();
        let destination = draft
            .location
            .as_deref()
            .map(|location| muster_core::navigation::worktree_destination(location, &task_name));
        let repo = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == draft.repo_id);
        let busy = draft.busy;
        let ready = repo.is_some()
            && matches!(destination, Some(Ok(_)))
            && !busy
            && !draft.loading_defaults
            && !draft.branch.read(cx).value().trim().is_empty()
            && !draft.base.read(cx).value().trim().is_empty();
        let field =
            |id: &'static str, label: &'static str, state: &Entity<InputState>, branch: bool| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(compact::ROW_TEXT_PX))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(
                        Input::new(state)
                            .id(id)
                            .disabled(busy)
                            .bg(roles.surface_base)
                            .aria_label(label)
                            .when(branch, |input| {
                                input.prefix(
                                    Icon::new(IconName::GitBranch)
                                        .size(px(compact::ICON))
                                        .text_color(roles.text_muted),
                                )
                            })
                            .w_full(),
                    )
            };
        let cancel_button = cx.weak_entity();
        let cancel_dialog = cx.weak_entity();
        let submit_button = cx.weak_entity();
        Dialog::new(cx)
            .bg(roles.surface_raised)
            .border_color(roles.border_strong)
            .width(px(496.))
            .centered()
            .title("Create worktree")
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .min_w_0()
                    .when_some(repo, |body, repo| {
                        body.child(repository_identity(repo, roles))
                    })
                    .child(field("worktree-task", "Task name", &draft.task, false))
                    .child(field("worktree-branch", "New branch", &draft.branch, true))
                    .child(field(
                        "worktree-base",
                        "Starting from branch",
                        &draft.base,
                        true,
                    ))
                    .when_some(destination, |body, preview| {
                        let directory = div().flex().flex_col().gap_1().min_w_0().child(
                            div()
                                .text_xs()
                                .text_color(roles.text_muted)
                                .child("New directory"),
                        );
                        body.child(match preview {
                            Ok(path) => {
                                directory
                                    .child(worktree_path(
                                        "worktree-destination",
                                        &path.to_string_lossy(),
                                    ))
                                    .child(div().text_xs().text_color(roles.text_muted).child(
                                        "The task name determines the folder, not the branch.",
                                    ))
                            }
                            Err(reason) => directory.child(
                                div()
                                    .id("worktree-destination")
                                    .test_support()
                                    .role(gpui_kit::Role::Alert)
                                    .text_xs()
                                    .text_color(roles.status.warning)
                                    .aria_label(reason.clone())
                                    .child(reason),
                            ),
                        })
                    }),
            )
            .footer(worktree_footer(
                roles,
                draft.error.as_deref().or_else(|| {
                    repo.is_none()
                        .then_some("This repository is no longer available.")
                }),
                draft.loading_defaults.then_some("Checking Git defaults…"),
                DialogFooter::new()
                    .child(
                        Button::new("worktree-cancel")
                            .label("Cancel")
                            .disabled(busy)
                            .on_click(move |_, _window, cx| {
                                let _ = cancel_button.update(cx, |app, cx| {
                                    close_worktree_dialog(app, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("worktree-create")
                            .primary()
                            .label(if draft.busy {
                                "Creating…"
                            } else {
                                "Create and open shell"
                            })
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                let _ = submit_button
                                    .update(cx, |app, cx| app.submit_worktree(window, cx));
                            }),
                    ),
            ))
            .on_cancel(move |_, _, cx| {
                let _ = cancel_dialog.update(cx, |app, cx| {
                    close_worktree_dialog(app, cx);
                    cx.notify();
                });
                false
            })
            .into_any_element()
    }

    pub(crate) fn worktree_removal_dialog(
        &self,
        draft: &WorktreeRemovalDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let roles = Roles::of(cx);
        let id = draft.checkout_id.clone();
        let request_id = draft.request_id;
        let info = draft.info.as_ref();
        let loading = draft.loading;
        let busy = draft.busy;
        let dirty_confirmed = draft.dirty_confirmed;
        let unmerged_confirmed = draft.unmerged_confirmed;
        let delete_branch = draft.delete_branch;
        let checkout = self.navigation.checkout(&id);
        let repo = self
            .navigation
            .repos
            .iter()
            .find(|repo| repo.id == draft.repo_id);
        // A fresh detached HEAD takes precedence over an older sidebar branch.
        let branch = match info {
            Some(info) => info.branch.as_deref(),
            None => checkout.and_then(|checkout| checkout.branch.as_deref()),
        }
        .unwrap_or("detached HEAD");
        let path = info
            .map(|info| info.path.as_str())
            .or_else(|| checkout.map(|checkout| checkout.canonical_path.as_str()))
            .unwrap_or(&id);
        let valid_checkout = repo.is_some_and(|repo| repo.kind == RepoKind::Git)
            && checkout.is_some_and(|checkout| {
                !checkout.is_primary
                    && !checkout.is_missing
                    && self.navigation.home.as_deref() != Some(&id)
            });
        let session_names = checkout
            .map(|checkout| {
                checkout
                    .sessions
                    .iter()
                    .map(|session| session.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let retained_terminals = self
            .terminals_state
            .terminals
            .iter()
            .filter(|(session_id, terminal)| {
                terminal.checkout_id == id && self.navigation.session(session_id).is_none()
            })
            .map(|(session_id, _)| format!("Terminal {session_id}"))
            .collect::<Vec<_>>();
        let pending_ids = self
            .navigation
            .pending
            .iter()
            .filter(|(_, pending)| *pending == &id)
            .map(|(request, _)| request.clone())
            .collect::<Vec<_>>();
        let has_terminal = self.checkout_has_terminal_activity(&id);
        let has_pending = !pending_ids.is_empty();
        let can_archive = !busy && valid_checkout && !has_terminal;
        let can_delete = !loading
            && !busy
            && valid_checkout
            && !has_terminal
            && info.is_some_and(|info| {
                (info.dirty_files.is_empty() || dirty_confirmed)
                    && (info.branch.is_some() || info.unmerged_commits == 0 || unmerged_confirmed)
            });
        let shell_checkout_id = id.clone();
        let open_shell = cx.weak_entity();
        let toggle_dirty = cx.weak_entity();
        let toggle_unmerged = cx.weak_entity();
        let toggle_branch = cx.weak_entity();
        let archive = cx.weak_entity();
        let delete = cx.weak_entity();
        let close_for_cancel = cx.weak_entity();
        let close_for_escape = cx.weak_entity();
        Dialog::new(cx)
            .bg(roles.surface_raised)
            .border_color(roles.border_strong)
            .width(px(520.))
            .centered()
            .title("Archive or delete worktree")
            .child({
                let mut content = div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap_2()
                    .when_some(repo, |body, repo| body.child(repository_identity(repo, roles)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(Icon::new(IconName::GitBranch).size(px(compact::ICON)).text_color(roles.text_muted))
                            .child(
                                div()
                                    .id("worktree-removal-branch")
                                    .test_support()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .text_size(px(compact::ROW_TEXT_PX))
                                    .font_weight(FontWeight::MEDIUM)
                                    .aria_label(branch.to_owned())
                                    .child(branch.to_owned())
                                    .resting_tooltip(branch.to_owned()),
                            ),
                    )
                    .child(worktree_path("worktree-removal-path", path))
                    .child(
                        div()
                            .text_xs()
                            .child("Archive hides this worktree, keeps every file and branch, and does not run Git. Delete removes this worktree directory and its Git registration."),
                    );
                if let Some(info) = info {
                    if info.dirty_files.is_empty() {
                        content = content.child(
                            div()
                                .text_xs()
                                .text_color(roles.text_muted)
                                .child("No uncommitted files."),
                        );
                    } else {
                        let mut preview = div()
                            .w_full()
                            .rounded(px(compact::CONTROL_RADIUS))
                            .bg(roles.surface_inset)
                            .p_2()
                            .text_size(px(12.))
                            .child(div().flex().items_center().gap_1()
                                .text_color(roles.status.warning)
                                .child(Icon::new(IconName::TriangleAlert).size(px(compact::ICON)))
                                .child(div().flex_1().min_w_0().child(format!(
                                    "{} uncommitted file{} may be lost if you delete this worktree:",
                                    info.dirty_files.len(),
                                    if info.dirty_files.len() == 1 { "" } else { "s" }
                                ))));
                        for file in info.dirty_files.iter().take(8) {
                            let path = escape_git_path(file);
                            preview = preview.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .text_xs()
                                    .text_color(roles.text_muted)
                                    .child(path.clone())
                                    .resting_tooltip(path),
                            );
                        }
                        if info.dirty_files.len() > 8 {
                            preview = preview.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(roles.text_muted)
                                    .child(format!("and {} more…", info.dirty_files.len() - 8)),
                            );
                        }
                        content = content
                            .child(preview)
                            .child(Button::new("worktree-commit-shell")
                                .text()
                                .cursor_default()
                                .label("Open a shell to commit or stash first")
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    let _ = open_shell.update(cx, |app, cx| {
                                        close_worktree_dialog(app, cx);
                                        app.request_terminal(&shell_checkout_id, window, cx);
                                    });
                                }))
                            .child(
                                Checkbox::new("worktree-confirm-dirty")
                                    .disabled(busy)
                                    .checked(dirty_confirmed)
                                    .label("I understand uncommitted files may be lost; delete anyway.")
                                    .on_change(move |checked, _, cx| {
                                        let _ = toggle_dirty.update(cx, |app, cx| {
                                            if let Some(draft) = app
                                                .dialogs.worktree_removal
                                                .as_mut()
                                                .filter(|draft| draft.request_id == request_id)
                                            {
                                                draft.dirty_confirmed = *checked;
                                                draft.error = None;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            );
                    }
                    if let Some(note) = submodule_removal_note(&info.submodules) {
                        content = content.child(
                            div()
                                .id("worktree-submodules")
                                .test_support()
                                .text_xs()
                                .text_color(roles.text_muted)
                                .child(note),
                        );
                    }
                    if info.unmerged_commits > 0 {
                        let warning = if info.branch.is_some() {
                            format!(
                                "Branch {} has {} commit{} not merged into {}. The branch is kept unless you choose to delete it.",
                                info.branch.as_deref().unwrap_or_default(),
                                info.unmerged_commits,
                                if info.unmerged_commits == 1 { "" } else { "s" },
                                info.default_branch.as_deref().unwrap_or("the default branch")
                            )
                        } else {
                            format!(
                                "Detached HEAD has {} commit{} unreachable from branches, remotes, or tags. Deleting this worktree may lose them.",
                                info.unmerged_commits,
                                if info.unmerged_commits == 1 { "" } else { "s" }
                            )
                        };
                        content = content.child(
                            div()
                                .p_2()
                                .rounded(px(compact::CONTROL_RADIUS))
                                .bg(roles.surface_inset)
                                .text_size(px(12.))
                                .text_color(roles.status.warning)
                                .child(warning),
                        );
                        if info.branch.is_none() {
                            content = content.child(
                                Checkbox::new("worktree-confirm-unmerged")
                                    .disabled(busy)
                                    .checked(unmerged_confirmed)
                                    .label("I understand these detached commits may be lost; delete anyway.")
                                    .on_change(move |checked, _, cx| {
                                        let _ = toggle_unmerged.update(cx, |app, cx| {
                                            if let Some(draft) = app
                                                .dialogs.worktree_removal
                                                .as_mut()
                                                .filter(|draft| draft.request_id == request_id)
                                            {
                                                draft.unmerged_confirmed = *checked;
                                                draft.error = None;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                    }
                    if let Some(branch) = info.branch.as_deref() {
                        content = content.child(
                            Checkbox::new("worktree-delete-branch")
                                .disabled(busy)
                                .checked(delete_branch)
                                .label(format!(
                                    "Delete local branch {}{}",
                                    branch,
                                    if info.unmerged_commits > 0 {
                                        format!(
                                            " and its {} commit{} not merged into {}",
                                            info.unmerged_commits,
                                            if info.unmerged_commits == 1 { "" } else { "s" },
                                            info.default_branch.as_deref().unwrap_or("the default branch")
                                        )
                                    } else {
                                        String::new()
                                    }
                                ))
                                .on_change(move |checked, _, cx| {
                                    let _ = toggle_branch.update(cx, |app, cx| {
                                        if let Some(draft) = app
                                            .dialogs.worktree_removal
                                            .as_mut()
                                            .filter(|draft| draft.request_id == request_id)
                                        {
                                            draft.delete_branch = *checked;
                                            draft.error = None;
                                        }
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                }
                if has_terminal {
                    let mut sessions = div()
                        .text_xs()
                        .text_color(roles.status.warning)
                        .child("Close these terminal sessions before archiving or deleting:");
                    for name in &session_names {
                        sessions = sessions.child(div().text_size(px(11.)).child(name.clone()));
                    }
                    for name in &retained_terminals {
                        sessions = sessions.child(div().text_size(px(11.)).child(name.clone()));
                    }
                    content = content.child(sessions);
                }
                if has_pending {
                    let mut pending = div()
                        .text_size(px(12.))
                        .text_color(roles.status.warning)
                        .child("Wait for terminal creation to finish before continuing:");
                    for request in &pending_ids {
                        pending = pending.child(div().text_size(px(11.)).child(request.clone()));
                    }
                    content = content.child(pending);
                }
                content
            })
            .footer(worktree_footer(
                roles,
                draft.error.as_deref(),
                if busy {
                    Some("Worktree operation in progress…")
                } else {
                    loading.then_some("Checking Git worktree…")
                },
                DialogFooter::new()
                    // The destructive action stands on its own at the far end of
                    // the footer: it is the one button here that cannot be taken
                    // back, and the two that keep the worktree are on the other.
                    .child(
                        Button::new("worktree-delete")
                            .danger()
                            // The destructive action wears an edge of its own:
                            // it is a button like the two beside it, and the
                            // one that cannot be taken back.
                            .outline()
                            .label("Delete worktree")
                            .disabled(!can_delete)
                            .on_click(move |_, window, cx| {
                                let _ = delete.update(cx, |app, cx| {
                                    app.submit_worktree_delete(window, cx)
                                });
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("worktree-removal-cancel")
                            .label("Cancel")
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let _ = close_for_cancel.update(cx, |app, cx| {
                                    close_worktree_dialog(app, cx);
                                });
                            }),
                    )
                    .child(
                        Button::new("worktree-archive")
                            .label("Archive")
                            .disabled(!can_archive)
                            .on_click(move |_, _, cx| {
                                let _ = archive.update(cx, |app, cx| app.submit_worktree_archive(cx));
                            }),
                    ),
            ))
            .on_cancel(move |_, _, cx| {
                let _ = close_for_escape.update(cx, close_worktree_dialog);
                false
            })
            .into_any_element()
    }
}
