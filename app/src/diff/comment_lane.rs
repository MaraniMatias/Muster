//! Comment gestures live in the diff's marker lane. Hit testing uses the
//! actual painted rows (including wrapping and inline annotations), not a
//! line-height estimate. A preview never changes the editor or clipboard.
use super::*;
use crate::review::range::{Edge, Source, Span, GAP};
use gpui_kit::component::diff::{DiffDecoration, DiffGutterMarker, DiffLineRange};
use gpui_kit::component::WindowExt;
use gpui_kit::{
    canvas, App, Bounds, ClickEvent, MouseButton, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, WeakEntity, Window,
};
use std::{cell::RefCell, rc::Rc};

/// The toolkit eagerly indexes every marker passed to it, including those
/// outside its virtual list. Store just source numbers when a file is parsed.
/// Context has a single gutter, on the modified side in unified mode.
#[derive(Clone, Default)]
pub(super) struct MarkerRows {
    removed: Rc<[usize]>,
    modified: Rc<[usize]>,
    pub(super) has_context: bool,
}

impl MarkerRows {
    pub(super) fn new(file: &DiffFile) -> Self {
        let mut removed = Vec::new();
        let mut modified = Vec::new();
        for (position, _) in file.source_lines() {
            match position.side() {
                DiffSide::Original => removed.push(position.line()),
                DiffSide::Modified => modified.push(position.line()),
            }
        }
        Self {
            removed: removed.into(),
            modified: modified.into(),
            has_context: false,
        }
    }

    pub(super) fn contains(&self, side: DiffSide, line: usize) -> bool {
        self.numbers(side).binary_search(&line).is_ok()
    }

    fn numbers(&self, side: DiffSide) -> &[usize] {
        match side {
            DiffSide::Original => &self.removed,
            DiffSide::Modified => &self.modified,
        }
    }
}

impl DiffView {
    /// Work in source coordinates, never screen y / row height. Each side
    /// can start in a different file, or above the viewport in a long run
    /// of the opposite side. Supply enough rows for a window plus overscan.
    pub(crate) fn visible_markers(
        &self,
        state: &DiffState,
        height: Pixels,
    ) -> Vec<DiffGutterMarker> {
        // The window bounds the patch, including before the first layout.
        // Count whole source rows conservatively; wrapping only reduces it.
        let budget = (f32::from(height) / crate::theme::compact::ROW_TEXT_PX).ceil() as usize + 16;
        let mut markers = Vec::new();
        let files = state.files();
        for side in [DiffSide::Original, DiffSide::Modified] {
            if self
                .lane_rows
                .iter()
                .all(|rows| rows.numbers(side).is_empty())
            {
                continue;
            }
            let first = state.top_visible_line(side);
            let start = first
                .as_ref()
                .and_then(|pos| files.iter().position(|file| file.path() == pos.path()))
                .unwrap_or(0);
            let mut left = budget;
            for (file, rows) in files.iter().zip(&self.lane_rows).skip(start) {
                if state.is_file_collapsed(file.path()) {
                    continue;
                }
                let numbers = rows.numbers(side);
                let offset = first
                    .as_ref()
                    .filter(|pos| pos.path() == file.path())
                    .map_or(0, |pos| {
                        numbers
                            .partition_point(|line| *line < pos.line())
                            .saturating_sub(4)
                    });
                for &line in numbers[offset..].iter().take(left) {
                    let id = if side == DiffSide::Original {
                        "review-old"
                    } else {
                        "review-new"
                    };
                    let position = DiffLinePosition::new(file.path().clone(), side, line);
                    markers.push(DiffGutterMarker::new((id, line), position));
                    left -= 1;
                }
                if left == 0 {
                    break;
                }
            }
        }
        markers
    }
}

#[derive(Default)]
pub(super) struct Geometry {
    rows: Vec<(Bounds<Pixels>, DiffLinePosition)>,
    pub(super) pinned_bottom: Pixels,
    viewport: Bounds<Pixels>,
}

impl Geometry {
    fn hit(&self, point: Point<Pixels>) -> Option<&DiffLinePosition> {
        if !self.viewport.contains(&point) {
            return None;
        }
        self.rows
            .iter()
            .find(|(bounds, _)| point.y >= bounds.top() && point.y < bounds.bottom())
            .map(|(_, pos)| pos)
    }

    // Only scroll while the pointer is over a valid source row near an edge.
    fn scroll_target(&self, drag: &Drag, point: Point<Pixels>) -> Option<DiffLinePosition> {
        let down = self.viewport.bottom() - point.y <= px(28.);
        let up = point.y - self.viewport.top() <= px(28.);
        if !down && !up {
            return None;
        }
        let hit = self.hit(point)?;
        drag.at(hit).ok()?;
        let source = &drag.source;
        let row = source.locate(hit).ok()?;
        let step = if down { 1 } else { -1 };
        let next = source.position(row.checked_add_signed(step)?)?;
        drag.at(&next).ok()?;
        let (_, first) = self.rows.iter().find(|(bounds, pos)| {
            bounds.bottom() > self.viewport.top() && pos.path() == hit.path()
        })?;
        let target = source.locate(first).ok()?.checked_add_signed(step)?;
        source.position(target)
    }
}

pub(super) type Layout = Rc<RefCell<Geometry>>;

#[derive(Clone, Copy)]
enum Gesture {
    Add,
    Resize(Span, Option<Edge>),
}

pub(super) struct Drag {
    source: Rc<Source>,
    from: usize,
    gesture: Gesture,
    preview: Result<Span, &'static str>,
    pointer: Option<Point<Pixels>>,
    _scroll: gpui_kit::Task<()>,
    _activation: Subscription,
}

impl Drag {
    fn at(&self, target: &DiffLinePosition) -> Result<Span, &'static str> {
        let to = self.source.locate(target)?;
        match self.gesture {
            Gesture::Add => self.source.between(self.from, to),
            Gesture::Resize(span, edge) => {
                if to == self.from {
                    return self.source.click(span, to);
                }
                let edge = edge.unwrap_or(if to < self.from {
                    Edge::Start
                } else {
                    Edge::End
                });
                self.source.resize(span, edge, to)
            }
        }
    }

    fn valid(&self, app: &TerminalWindow, cx: &App) -> bool {
        self.source.current(app)
            && app
                .diff_pane
                .diff_view
                .as_ref()
                .is_some_and(|view| !view.state.read(cx).is_file_collapsed(&self.source.path))
            && match self.gesture {
                Gesture::Add => app.review.composer.is_none(),
                Gesture::Resize(span, _) => app.review.composer.as_ref().is_some_and(|draft| {
                    !draft.collapsed
                        && draft.span() == span
                        && draft
                            .source
                            .as_ref()
                            .is_some_and(|source| Rc::ptr_eq(source, &self.source))
                }),
            }
    }
}

impl TerminalWindow {
    fn comment_down(
        &mut self,
        pos: &DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The lane captures the press before normal tooltip dismissal.
        self.frame.tooltips.update(cx, |tips, cx| tips.hide(cx));
        let (source, from, gesture) = if let Some(draft) = self.review.composer.as_ref() {
            if draft.collapsed {
                self.push_info(
                    "Resume the draft before adjusting its range or starting another note.",
                    cx,
                );
                return;
            }
            let Some(source) = draft
                .source
                .as_ref()
                .filter(|source| draft.current(self) && source.path == pos.path().as_str())
            else {
                self.push_info(
                    "Save or cancel the open draft before starting another note.",
                    cx,
                );
                return;
            };
            let span = draft.span();
            let Ok(from) = source.locate(pos) else {
                return;
            };
            let single_handle =
                span.start == span.end && source.handle(span, Edge::Start).as_ref() == Some(pos);
            let edge = (!single_handle).then(|| source.edge_at(span, from));
            (source.clone(), from, Gesture::Resize(span, edge))
        } else {
            let Some(source) = Source::load(self, pos.path().as_str()) else {
                return;
            };
            let Ok(from) = source.locate(pos) else {
                return;
            };
            (Rc::new(source), from, Gesture::Add)
        };
        let timer = cx.background_executor().clone();
        let scroll = cx.spawn_in(window, async move |weak, cx| loop {
            timer.timer(std::time::Duration::from_millis(85)).await;
            if weak
                .update(cx, |app, cx| app.scroll_comment_drag(cx))
                .is_err()
            {
                break;
            }
        });
        let mut drag = Drag {
            source,
            from,
            gesture,
            preview: Err(GAP),
            pointer: None,
            _scroll: scroll,
            _activation: cx.observe_window_activation(window, |app, window, cx| {
                if !window.is_window_active() {
                    app.cancel_comment_drag(cx);
                }
            }),
        };
        drag.preview = drag.at(pos);
        if let Some(view) = self.diff_pane.diff_view.as_mut() {
            view.drag = Some(drag);
            cx.notify();
        }
    }

    fn cancel_comment_drag(&mut self, cx: &mut Context<Self>) {
        if self
            .diff_pane
            .diff_view
            .as_mut()
            .and_then(|view| view.drag.take())
            .is_some()
        {
            cx.notify();
        }
    }

    fn scroll_comment_drag(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.diff_pane.diff_view.as_ref() else {
            return;
        };
        let Some(drag) = view.drag.as_ref() else {
            return;
        };
        if !drag.valid(self, cx) {
            self.cancel_comment_drag(cx);
            return;
        }
        let Some(point) = drag.pointer else {
            return;
        };
        let layout = view.geometry.borrow();
        let target = layout.scroll_target(drag, point);
        let preview = layout.hit(point).map_or(Err(GAP), |pos| drag.at(pos));
        drop(layout);
        if let Some(target) = target {
            view.state
                .update(cx, |state, cx| state.scroll_to_line(target, cx));
        }
        if preview != drag.preview {
            let view = self.diff_pane.diff_view.as_mut().expect("drag has a view");
            if let Some(drag) = view.drag.as_mut() {
                drag.preview = preview;
            }
            cx.notify();
        }
    }

    fn comment_move(
        &mut self,
        layout: &Geometry,
        point: Point<Pixels>,
        finish: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self
            .diff_pane
            .diff_view
            .as_ref()
            .and_then(|view| view.drag.as_ref())
        else {
            return;
        };
        if !drag.valid(self, cx) {
            self.cancel_comment_drag(cx);
            return;
        }
        // Crossing onto source while held is still a range gesture. A gap,
        // card or release outside the patch is not a new endpoint.
        let view = self.diff_pane.diff_view.as_mut().expect("drag has a view");
        if !finish {
            let Some(drag) = view.drag.as_mut() else {
                return;
            };
            drag.pointer = Some(point);
            let candidate = layout.hit(point).map_or(Err(GAP), |pos| drag.at(pos));
            if drag.preview != candidate {
                drag.preview = candidate;
                cx.notify();
            }
            return;
        }
        let Some(drag) = view.drag.take() else {
            return;
        };
        cx.notify();
        let Some(pos) = layout.hit(point) else {
            return;
        };
        match (drag.gesture, drag.at(pos)) {
            (_, Err(reason)) => self.push_info(reason, cx),
            (Gesture::Add, Ok(span)) => {
                // Only reveal an off-screen anchor or a card that would open
                // below the fold. Reversing a short drag must not scroll.
                let anchor = drag.source.handle(span, Edge::End);
                let reveal = layout
                    .rows
                    .iter()
                    .find(|(_, row)| Some(row) == anchor.as_ref())
                    .is_none_or(|(bounds, _)| {
                        layout.viewport.bottom() - bounds.bottom() < px(124.)
                    });
                self.open_comment(drag.source, span, window, cx);
                if reveal && let Some(view) = self.diff_pane.diff_view.as_mut() {
                    view.resume_composer = true;
                }
            }
            (Gesture::Resize(original, _), Ok(span)) if original != span => {
                self.adjust_review_range(Ok(span), window, cx)
            }
            _ => {}
        }
    }

    /// A replacement can invalidate a pointer gesture between frames. Drop
    /// it before either the editor or the gutter derives its preview.
    pub(super) fn update_comment_drag(&mut self, cx: &mut Context<Self>) -> Option<Span> {
        let drag = self.diff_pane.diff_view.as_ref()?.drag.as_ref()?;
        if !drag.valid(self, cx) {
            self.cancel_comment_drag(cx);
            return None;
        }
        drag.preview.ok()
    }

    pub(crate) fn comment_preview(&self) -> Option<DiffLineRange> {
        let drag = self.diff_pane.diff_view.as_ref()?.drag.as_ref()?;
        Some(drag.preview.ok()?.range(&drag.source.path))
    }

    /// Use the stats slot, not another row above the lines being measured.
    pub(super) fn comment_drag_status(&self, roles: Roles) -> Option<AnyElement> {
        let drag = self.diff_pane.diff_view.as_ref()?.drag.as_ref()?;
        let (label, caption, ink) = match drag.preview {
            Ok(span) => {
                let side = span.side.as_str();
                let caption = if span.start == span.end {
                    format!("{side} {}", span.start)
                } else {
                    format!("{side} {}–{}", span.start, span.end)
                };
                (
                    review_card_range(side, span.start, span.end),
                    caption,
                    roles.accent,
                )
            }
            Err(reason) => (
                reason.to_owned(),
                match reason {
                    crate::review::range::OTHER_SIDE => "Other side",
                    GAP => "Outside hunk",
                    _ => "Invalid range",
                }
                .to_owned(),
                roles.status.warning,
            ),
        };
        Some(
            div()
                .id("review-range-preview")
                .test_support()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .overflow_hidden()
                .aria_label(label.clone())
                .text_color(ink)
                .child(
                    gpui_kit::component::Icon::new(IconName::MessageSquare)
                        .size(px(crate::theme::compact::ICON)),
                )
                .child(div().min_w_0().truncate().child(caption))
                .resting_tooltip(label)
                .into_any_element(),
        )
    }

    pub(super) fn comment_lane(
        &self,
        viewer: Diff,
        roles: Roles,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Diff, AnyElement) {
        let weak = cx.weak_entity();
        let view = self
            .diff_pane
            .diff_view
            .as_ref()
            .expect("diff was prepared");
        let layout = view.geometry.clone();
        let marks = view.visible_markers(view.state.read(cx), window.viewport_size().height);
        let draft = self
            .review
            .composer
            .as_ref()
            .filter(|draft| !draft.collapsed && draft.current(self));
        let preview = view
            .drag
            .as_ref()
            .and_then(|drag| drag.preview.ok().map(|span| (&drag.source, span)));
        let active = preview
            .or_else(|| draft.and_then(|draft| Some((draft.source.as_ref()?, draft.span()))));
        let handles = [Edge::Start, Edge::End]
            .map(|edge| active.and_then(|(source, span)| source.handle(span, edge)));
        let mark = self
            .comment_preview()
            .or_else(|| self.review_selection_range());
        let alpha = if view.drag.is_some() {
            0.24
        } else if draft.is_some() {
            0.17
        } else {
            0.11
        };
        let overlay = dispatcher(weak.clone(), layout.clone());
        let dragging = view.drag.is_some();
        let viewer = viewer
            .decorations(mark.map(|range| {
                DiffDecoration::new(range).with_background(roles.accent.opacity(alpha))
            }))
            .gutter_markers(marks)
            .render_gutter_marker(move |marker, _, _| {
                marker_button(marker, &handles, &weak, &layout, roles, dragging)
            });
        (viewer, overlay)
    }
}

fn marker_button(
    marker: &DiffGutterMarker,
    handles: &[Option<DiffLinePosition>; 2],
    weak: &WeakEntity<TerminalWindow>,
    layout: &Layout,
    roles: Roles,
    dragging: bool,
) -> AnyElement {
    let pos = marker.position();
    let start = handles[0].as_ref() == Some(pos);
    let end = handles[1].as_ref() == Some(pos);
    let (icon, label) = match (start, end) {
        (true, true) => (IconName::ChevronsUpDown, "Drag to extend either end"),
        (true, false) => (IconName::ChevronUp, "Drag the first line"),
        (false, true) => (IconName::ChevronDown, "Drag the last line"),
        _ if handles.iter().any(Option::is_some) => (IconName::Plus, "Adjust the nearest end"),
        _ => (IconName::Plus, "Click or drag to comment"),
    };
    let side = if pos.side() == DiffSide::Original {
        "old"
    } else {
        "new"
    };
    let layout = layout.clone();
    let row = pos.clone();
    let down = weak.clone();
    let from = pos.clone();
    let key = weak.clone();
    let anchor = pos.clone();
    div()
        .id(marker.id().clone())
        .test_support()
        .relative()
        .size_full()
        .rounded(px(crate::theme::compact::CONTROL_RADIUS))
        .when(!start && !end, |lane| {
            lane.group_hover("diff-line", |lane| lane.bg(roles.selected))
                .hover(|lane| lane.bg(roles.selected_hover))
        })
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button != MouseButton::Left {
                return;
            }
            window.prevent_default();
            gpui_kit::component::GlobalState::suppress_text_selection(cx);
            let _ = down.update(cx, |app, cx| app.comment_down(&from, window, cx));
            cx.stop_propagation();
        })
        .on_prepaint(move |bounds, window, _| {
            if bounds.intersects(&window.content_mask().bounds) {
                layout.borrow_mut().rows.push((bounds, row));
            }
        })
        .child(
            Button::new("review-line")
                .ghost()
                .when(start || end, |button| {
                    button.primary().cursor(gpui_kit::CursorStyle::ResizeUpDown)
                })
                .xsmall()
                .p_0()
                .size_full()
                .tab_stop(false)
                .when(start || end, |button| button.icon(icon))
                .when(!start && !end, |button| {
                    // Keep the hit target mounted. Reveal only the glyph.
                    button.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size_full()
                            .opacity(0.)
                            .group_hover("diff-line", |glyph| glyph.opacity(1.))
                            .child(gpui_kit::component::Icon::new(icon).size(px(14.))),
                    )
                })
                .accessibility_label(format!("{label} · {side} line {}", pos.line()))
                .when(!dragging, |button| button.resting_tooltip(label))
                .on_click(move |event, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        let _ = key.update(cx, |app, cx| {
                            app.begin_review_note(
                                &DiffLineRange::new(
                                    anchor.path().clone(),
                                    anchor.side(),
                                    anchor.line(),
                                    anchor.line(),
                                ),
                                window,
                                cx,
                            )
                        });
                    }
                }),
        )
        .into_any_element()
}

fn dispatcher(weak: WeakEntity<TerminalWindow>, layout: Layout) -> AnyElement {
    let movement = weak.clone();
    let release = weak.clone();
    let exit = weak;
    let bounds = layout.clone();
    canvas(
        move |viewport, window, cx| {
            let mut viewport = viewport;
            let top = bounds.borrow().pinned_bottom.max(viewport.top());
            viewport.size.height = (viewport.bottom() - top).max(px(0.));
            viewport.origin.y = top;
            bounds.borrow_mut().viewport = viewport;
            // With no active text, mouse down has nothing to preserve.
            let mut guards = Vec::new();
            if !gpui_kit::base::TextSelection::has_selection(window, cx) {
                return guards;
            }
            // Use viewport-local IDs rather than one ID per source line.
            for (index, (cell, _)) in bounds.borrow().rows.iter().enumerate() {
                let rect = cell.intersect(&viewport);
                if rect.size.height <= px(0.) {
                    continue;
                }
                let mut guard = div()
                    .id(("review-guard", index))
                    .size_full()
                    .keep_text_selection("preserve")
                    .into_any_element();
                guard.prepaint_as_root(rect.origin, rect.size.into(), window, cx);
                guards.push(guard);
            }
            guards
        },
        move |_, guards, window, cx| {
            for mut guard in guards {
                guard.paint(window, cx);
            }
            let moving = layout.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let _ = movement.update(cx, |app, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        app.comment_move(&moving.borrow(), event.position, false, window, cx);
                    } else {
                        app.cancel_comment_drag(cx);
                    }
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && event.button == MouseButton::Left {
                    let _ = release.update(cx, |app, cx| {
                        app.comment_move(&layout.borrow(), event.position, true, window, cx)
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.capture() {
                    let _ = exit.update(cx, |app, cx| app.cancel_comment_drag(cx));
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// A window key listener on the layout probe is outside the focused input's
/// dispatch path. Intercept Escape before either the editor or the diff acts.
pub(super) fn keys(window: &Window, cx: &mut Context<TerminalWindow>) -> Subscription {
    let weak = cx.weak_entity();
    let handle = window.window_handle();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() != handle
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        let key = &event.keystroke.key;
        let mods = event.keystroke.modifiers;
        let add = key == "enter" && mods.alt && !mods.platform && !mods.control && !mods.shift;
        if !add && key != "escape" {
            return;
        }
        let _ = weak.update(cx, |app, cx| {
            let Some(view) = &app.diff_pane.diff_view else {
                return;
            };
            if view.drag.is_some() {
                app.cancel_comment_drag(cx);
                cx.stop_propagation();
            } else if add && view.state.read(cx).focus_handle(cx).is_focused(window) {
                if app
                    .review
                    .composer
                    .as_ref()
                    .is_some_and(|draft| draft.collapsed)
                {
                    // Keyboard resume may need to remount an off-screen annotation.
                    if app.resume_review_note(window, cx)
                        && let Some(view) = app.diff_pane.diff_view.as_mut()
                    {
                        view.resume_composer = true;
                    }
                    cx.stop_propagation();
                } else if let Some(range) = view.state.read(cx).selected_lines() {
                    app.begin_review_note(&range, window, cx);
                    cx.stop_propagation();
                }
            }
        });
    })
}
