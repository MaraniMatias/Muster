//! The file picker's catalog is local to one dialog and one checkout.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use gpui_kit::component::command::{Command, CommandState};
use gpui_kit::{
    div, prelude::FluentBuilder, px, relative, AppContext, Context, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Task,
    TestSupportExt, Window,
};
use muster_core::{
    files::{quick_find, QuickFindResults, QuickFindSnapshot, MAX_QUICK_FIND_RESULTS},
    workspace::{Checkout, Repo},
};

use super::{dismiss, open_search_dialog, TerminalWindow};
use crate::theme::{
    compact::{CONTROL_RADIUS, ICON, INSET, ROW_TEXT_PX},
    Roles,
};

pub(super) struct Scan {
    cancelled: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub(super) fn active_source(app: &TerminalWindow) -> Option<(&Repo, &Checkout)> {
    if app.interaction.opening || app.interaction.closing {
        return None;
    }
    let id = app.navigation.active_checkout.as_deref()?;
    if app.navigation.archived.contains(id) || app.interaction.removing_checkouts.contains(id) {
        return None;
    }
    app.navigation.repos.iter().find_map(|repo| {
        repo.checkouts
            .iter()
            .find(|checkout| checkout.id == id && !checkout.is_missing)
            .map(|checkout| (repo, checkout))
    })
}

struct Source {
    repo: String,
    checkout: String,
    path: String,
}

impl Source {
    fn resolve<'a>(&self, app: &'a TerminalWindow) -> Option<(&'a Repo, &'a Checkout)> {
        active_source(app).filter(|(repo, checkout)| {
            repo.id == self.repo
                && checkout.id == self.checkout
                && checkout.canonical_path == self.path
        })
    }

    fn resolve_file<'a>(
        &self,
        app: &'a TerminalWindow,
        path: &str,
    ) -> Option<(&'a Repo, &'a Checkout)> {
        let source = self.resolve(app)?;
        let candidate = Path::new(&self.path).join(path);
        (!self
            .nested_roots(app)
            .any(|root| candidate.starts_with(root)))
        .then_some(source)
    }

    fn nested_roots<'a>(&self, app: &'a TerminalWindow) -> impl Iterator<Item = &'a Path> {
        let root = Path::new(&self.path);
        app.navigation
            .repos
            .iter()
            .flat_map(|repo| &repo.checkouts)
            .filter_map(move |checkout| {
                let path = Path::new(&checkout.canonical_path);
                (path != root && path.starts_with(root)).then_some(path)
            })
    }
}

#[derive(Default)]
struct Search {
    catalog: Option<Result<QuickFindSnapshot, String>>,
    query: SharedString,
    results: Rc<QuickFindResults>,
}

impl Search {
    fn filter(&mut self, query: SharedString) {
        self.results = Rc::new(match &self.catalog {
            Some(Ok(catalog)) => catalog.search(&query),
            _ => QuickFindResults::default(),
        });
        self.query = query;
    }

    fn empty_message(&self, query: &str) -> String {
        match &self.catalog {
            None => "Scanning the active work directory…".into(),
            Some(Err(error)) => {
                format!("Could not search files: {error}. Use the Files panel to browse instead.")
            }
            Some(Ok(catalog)) if catalog.is_empty() => "No files to search.".into(),
            Some(Ok(_)) if query.trim().is_empty() => "Type a file name or path.".into(),
            Some(Ok(_)) => "No matching files.".into(),
        }
    }
}

pub(super) fn open(
    app: &mut TerminalWindow,
    repo: Repo,
    checkout: Checkout,
    window: &mut Window,
    cx: &mut Context<TerminalWindow>,
) {
    let source = Rc::new(Source {
        repo: repo.id.clone(),
        checkout: checkout.id.clone(),
        path: checkout.canonical_path.clone(),
    });
    let nested_roots: Vec<PathBuf> = source.nested_roots(app).map(Path::to_path_buf).collect();
    let command = cx.new(|cx| CommandState::new(window, cx));
    let id = command.entity_id();
    let search = cx.new(|_| Search::default());
    let view = cx.weak_entity();
    let render_source = source.clone();
    let render_search = search.clone();
    // Re-rendering the open dialog must not reset the painted selection.
    let selected = Rc::new(Cell::new(0));
    open_search_dialog(
        app,
        window,
        cx,
        command.clone(),
        |dialog, cx| super::compact_dialog(dialog, cx, "Find files"),
        move |command, _, cx| {
            let query = command.read(cx).query(cx);
            let search = render_search.read(cx);
            let available = view
                .upgrade()
                .is_some_and(|view| render_source.resolve(view.read(cx)).is_some());
            let results = if available && search.query == query {
                search.results.clone()
            } else {
                Rc::default()
            };
            let message = if !available {
                "The active work directory changed. Reopen Find files to search it.".into()
            } else if search.catalog.is_some() && search.query != query {
                "Searching…".into()
            } else {
                search.empty_message(&query)
            };
            let query_command = command.downgrade();
            let confirm_command = query_command.clone();
            let search = render_search.clone();
            let view = view.clone();
            let source = render_source.clone();
            let limited = results.limited;
            let selected = selected.clone();
            selected.set(
                command
                    .read(cx)
                    .selected_index()
                    .map_or(0, |index| index.row),
            );
            let owner = view.upgrade();
            let statuses = owner.as_ref().and_then(|view| {
                let panel = &view.read(cx).files_panel;
                panel
                    .status_index
                    .get(&source.checkout)
                    .filter(|_| !panel.git_status_errors.contains_key(&source.checkout))
            });
            let items = results.paths.iter().enumerate().map(|(index, path)| {
                let selected = selected.clone();
                let marker = statuses
                    .and_then(|statuses| statuses.get(path))
                    .map_or("", |status| status.marker);
                let path = SharedString::from(path.clone());
                super::compact_result(path.clone(), move |cx| {
                    let roles = Roles::of(cx);
                    let (parent, name) = path.rsplit_once('/').unwrap_or(("/", path.as_str()));
                    div()
                        .id(format!("quick-file-{index}"))
                        .test_support()
                        .size_full()
                        .flex()
                        .items_center()
                        .gap(px(INSET))
                        .px(px(INSET))
                        .rounded(px(CONTROL_RADIUS))
                        .when(selected.get() == index, |row| row.bg(roles.selected))
                        .child(crate::file_icons::element(
                            format!("quick-icon-{index}"),
                            name,
                            false,
                            px(ICON),
                            &roles,
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .max_w(relative(0.43))
                                .truncate()
                                .text_size(px(ROW_TEXT_PX))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(roles.text)
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(roles.text_muted)
                                .child(parent.to_owned()),
                        )
                        .when(!marker.is_empty(), |row| {
                            row.child(crate::inspector::status_chip(
                                &format!("quick-{index}"),
                                marker,
                                roles,
                            ))
                        })
                        .into_any_element()
                })
            });
            let picker = Command::new(command)
                .aria_label("Find files")
                .placeholder("Search file names or paths…")
                .bordered(false)
                .filterable(false)
                .items(items)
                .on_select(move |index, _, _| selected.set(index.row))
                .footer(|state, _, cx| {
                    super::picker_footer(
                        "quick-find-footer",
                        "Open file",
                        state.matched_count() > 0,
                        cx,
                    )
                })
                .empty(move |_, _, cx| {
                    div()
                        .id("quick-find-empty")
                        .test_support()
                        .aria_label(message.clone())
                        .p_3()
                        .text_sm()
                        .text_color(Roles::of(cx).text_muted)
                        .child(message.clone())
                })
                .on_query(move |_, window, cx| {
                    let Some(command) = query_command.upgrade() else {
                        return;
                    };
                    let query = command.read(cx).query(cx);
                    search.update(cx, |search, cx| {
                        if search.query != query {
                            search.filter(query);
                            cx.notify();
                        }
                    });
                    window.refresh();
                })
                .on_confirm(move |index, window, cx| {
                    let Some(command) = confirm_command.upgrade() else {
                        return;
                    };
                    if command.read(cx).query(cx) != query {
                        return;
                    }
                    let Some(path) = results.paths.get(index.row).cloned() else {
                        return;
                    };
                    let _ = view.update(cx, |app, cx| {
                        if source.resolve_file(app, &path).is_none()
                            || !dismiss(app, id, window, cx)
                        {
                            return;
                        }
                        // Unlike a sidebar row, a search result must not switch
                        // worktrees after waiting for a save or formatter.
                        let source = source.clone();
                        app.request_document_transition(
                            Box::new(move |app, window, cx| {
                                let Some((repo, checkout)) = source.resolve_file(app, &path) else {
                                    return;
                                };
                                app.request_document(
                                    repo.clone(),
                                    checkout.clone(),
                                    path,
                                    window,
                                    cx,
                                );
                            }),
                            window,
                            cx,
                        );
                    });
                });
            if limited {
                picker.footer(|_, _, cx| {
                    div()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(Roles::of(cx).text_muted)
                        .child(format!("Showing the first {MAX_QUICK_FIND_RESULTS} matches. Keep typing to narrow your search."))
                })
            } else {
                picker
            }
        },
    );

    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    let worker = cx.background_spawn(async move {
        quick_find(&repo, &checkout, &nested_roots, || {
            worker_cancelled.load(Ordering::Relaxed)
        })
    });
    let task = cx.spawn_in(window, async move |view, cx| {
        let catalog = worker.await;
        let _ = view.update_in(cx, |app, window, cx| {
            if super::is_current(app, id) {
                let catalog = if source.resolve(app).is_some() {
                    catalog
                } else {
                    Err("the active work directory changed; reopen Find files".into())
                };
                let query = command.read(cx).query(cx);
                search.update(cx, |search, cx| {
                    search.catalog = Some(catalog);
                    search.filter(query);
                    cx.notify();
                });
                window.refresh();
            }
        });
    });
    if let Some(palette) = &mut app.dialogs.command_palette {
        palette.scan = Some(Scan {
            cancelled,
            _task: task,
        });
    }
}
