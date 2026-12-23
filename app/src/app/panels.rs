//! Native workspace panel layout. The navigation owns the saved dimensions;
//! each resizable group owns only the measurements for its current layout.
use gpui_kit::{
    component::resizable::{h_resizable, resizable_panel, v_resizable, ResizableState},
    div,
    prelude::FluentBuilder,
    px, AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Pixels, Styled,
    Window,
};
use muster_core::navigation::PanelLayout;

use super::TerminalWindow;
use crate::theme::compact::HEADER_HEIGHT;

// Same bounds as NavigationState::validate. A rescaled group may report
// sizes outside the limits actually applied to its children.
const SIDEBAR: std::ops::Range<f32> = 240.0..500.0;
const INSPECTOR: std::ops::Range<f32> = 200.0..480.0;

pub(super) struct PanelGroups {
    side: Entity<ResizableState>,
    stacked: Entity<ResizableState>,
    column: Entity<ResizableState>,
}

impl PanelGroups {
    pub(super) fn new(cx: &mut Context<TerminalWindow>) -> Self {
        Self {
            side: cx.new(|_| ResizableState::default()),
            stacked: cx.new(|_| ResizableState::default()),
            column: cx.new(|_| ResizableState::default()),
        }
    }

    fn horizontal(&self, layout: PanelLayout) -> &Entity<ResizableState> {
        match layout {
            PanelLayout::Side => &self.side,
            PanelLayout::Below => &self.stacked,
        }
    }
}

/// A missing slot means "keep the saved width", not "use the minimum".
/// In particular the column width must never overwrite the inspector's
/// independent width while the inspector is stacked or hidden.
fn panel_widths(sizes: &[Pixels], layout: PanelLayout) -> (Option<f32>, Option<f32>) {
    let sidebar = sizes
        .first()
        .map(|w| w.as_f32().clamp(SIDEBAR.start, SIDEBAR.end));
    let inspector = match layout {
        PanelLayout::Side => sizes
            .get(2)
            .map(|w| w.as_f32().clamp(INSPECTOR.start, INSPECTOR.end)),
        PanelLayout::Below => None,
    };
    (sidebar, inspector)
}

impl TerminalWindow {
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

    /// A group retains its own measurements. Recreate it after a late
    /// workspace restore, layout switch or change in the number of slots.
    pub(super) fn reset_panel_sizes(&mut self, cx: &mut Context<Self>) {
        self.frame.panels = PanelGroups::new(cx);
    }

    pub(crate) fn inspector_width(&self, cx: &App) -> f32 {
        let layout = self.navigation.panel_layout;
        let sizes = self.frame.panels.horizontal(layout).read(cx).sizes();
        let (sidebar, inspector) = panel_widths(sizes, layout);
        match layout {
            PanelLayout::Side => inspector.unwrap_or(self.navigation.panel_width),
            PanelLayout::Below => sidebar.unwrap_or(self.navigation.sidebar_width),
        }
    }

    /// A short inspector cannot show a folder heading and a file between
    /// its tabs, All changes and the review controls. Use the column's live
    /// size, or its requested split before layout.
    pub(crate) fn short_inspector(&self, cx: &App) -> bool {
        if self.navigation.panel_layout != PanelLayout::Below {
            return false;
        }
        let sizes = self.frame.panels.column.read(cx).sizes();
        let inspector = sizes.get(1).copied().unwrap_or_else(|| {
            let height = (self.frame.viewport.height - px(HEADER_HEIGHT)).max(px(0.));
            height * (1. - self.navigation.column_sidebar_share)
        });
        inspector < px(220.)
    }

    /// Both divider drags and post-layout measurements use the same slots.
    fn record_panel_widths(&mut self, cx: &mut Context<Self>) {
        if self.frame.injected || !self.navigation.panels_visible {
            return;
        }
        let layout = self.navigation.panel_layout;
        let sizes = self.frame.panels.horizontal(layout).read(cx).sizes();
        let (sidebar, inspector) = panel_widths(sizes, layout);
        let nav = &mut self.navigation;
        let sidebar = sidebar.unwrap_or(nav.sidebar_width);
        let inspector = inspector.unwrap_or(nav.panel_width);
        if (sidebar, inspector) != (nav.sidebar_width, nav.panel_width) {
            nav.sidebar_width = sidebar;
            nav.panel_width = inspector;
            self.persist();
        }
    }

    fn stacked_column(
        &self,
        sidebar: AnyElement,
        inspector: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = window.viewport_size().height - px(HEADER_HEIGHT);
        let min = px(120.);
        // Reserve space for the other panel before the first frame. Unlike
        // widths, heights can shrink when their sibling reaches its minimum.
        let top =
            (height * self.navigation.column_sidebar_share).clamp(min, (height - min).max(min));
        v_resizable("workspace-column")
            .with_state(&self.frame.panels.column)
            .child(
                resizable_panel()
                    .size(top)
                    .size_range(min..px(2000.))
                    .child(sidebar),
            )
            .child(
                resizable_panel()
                    .size((height - top).max(min))
                    .size_range(min..px(2000.))
                    .child(inspector),
            )
            .on_resize(cx.listener(|app, state: &Entity<ResizableState>, _, cx| {
                let [top, bottom, ..] = state.read(cx).sizes().as_slice() else {
                    return;
                };
                let total = top.as_f32() + bottom.as_f32();
                if total > 0. {
                    app.navigation.column_sidebar_share = (top.as_f32() / total).clamp(0.1, 0.9);
                    app.persist();
                }
            }))
            .into_any_element()
    }

    pub(super) fn workspace_panels(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Drag callbacks do not fire when a window resize rescales slots.
        // Read the live group after layout, never during its previous frame.
        let viewport = window.viewport_size();
        if self.frame.viewport != viewport {
            self.frame.viewport = viewport;
            let entity = cx.entity();
            window.defer(cx, move |_, cx| {
                entity.update(cx, |app, cx| app.record_panel_widths(cx))
            });
        }
        if self.frame.injected || !self.navigation.panels_visible {
            return body;
        }

        let sidebar = self.sidebar(window, cx);
        // Do not reserve an empty, transparent inspector slot on first launch.
        let inspector = if self.navigation.files_panel_visible {
            self.files_inspector(window, cx)
        } else {
            None
        };
        let layout = self.navigation.panel_layout;
        let (id, left, right) = match (layout, inspector) {
            (PanelLayout::Side, inspector) => ("workspace-panels", sidebar, inspector),
            (PanelLayout::Below, None) => ("workspace-panels-below", sidebar, None),
            (PanelLayout::Below, Some(inspector)) => (
                "workspace-panels-below",
                self.stacked_column(sidebar, inspector, window, cx),
                None,
            ),
        };

        let group = h_resizable(id)
            .with_state(self.frame.panels.horizontal(layout))
            .child(
                resizable_panel()
                    .flex_none()
                    .size(px(self.navigation.sidebar_width))
                    .size_range(px(SIDEBAR.start)..px(SIDEBAR.end))
                    .child(left),
            )
            .child(resizable_panel().child(body))
            .when_some(right, |group, inspector| {
                group.child(
                    resizable_panel()
                        .flex_none()
                        .size(px(self.navigation.panel_width))
                        .size_range(px(INSPECTOR.start)..px(INSPECTOR.end))
                        .child(inspector),
                )
            })
            .on_resize(cx.listener(|app, _, _, cx| {
                app.record_panel_widths(cx);
                cx.notify();
            }));
        // Never allow a tall tree to push the footer below the window.
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(group)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muster_core::navigation::NavigationState;

    #[test]
    fn clamped_group_slots_stay_inside_the_storage_contract() {
        for (left, right) in [(100., 900.), (730., 125.), (350., 255.)] {
            let slots = [px(left), px(550.), px(right)];
            let (sidebar, panel) = panel_widths(&slots, PanelLayout::Side);
            let saved = NavigationState {
                sidebar_width: sidebar.unwrap(),
                panel_width: panel.unwrap(),
                ..Default::default()
            };
            saved.validate().unwrap();
            assert_eq!(saved.sidebar_width, left.clamp(240., 500.));
            assert_eq!(saved.panel_width, right.clamp(200., 480.));
            assert_eq!(
                panel_widths(&slots[..2], PanelLayout::Side),
                (sidebar, None)
            );
            assert_eq!(panel_widths(&slots, PanelLayout::Below), (sidebar, None));
        }
        assert_eq!(panel_widths(&[], PanelLayout::Side), (None, None));
    }
}
