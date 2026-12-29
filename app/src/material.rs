//! Blur belongs to the native window. Its non-overlapping work area and
//! chrome paint their own tints once, without fading text or controls.
use gpui_kit::{
    base::Root, transparent_black, App, AppContext, Hsla, Styled, Task, WindowBackgroundAppearance,
    WindowHandle,
};
use muster_core::{settings::AppearanceSettings, window::WindowGeometry};

use crate::{
    app::{self, TerminalWindow},
    theme::Roles,
};

/// One resolved choice for the native window and its painted surfaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Material {
    Graphite,
    Glass,
}

impl TerminalWindow {
    /// Keep the saved request independent of the system accessibility veto.
    pub(crate) fn apply_appearance(
        &mut self,
        appearance: AppearanceSettings,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.frame.appearance != appearance {
            self.switch_sidebar_view(appearance.open_items);
            self.frame.appearance = appearance;
            self.frame.system_material.apply(self, window, cx);
        }
    }
}

impl Material {
    fn requested(self, appearance: AppearanceSettings) -> Self {
        if appearance.mode == muster_core::settings::PanelAppearance::Graphite {
            Self::Graphite
        } else {
            self
        }
    }

    pub(crate) fn work_surface(self, color: Hsla, opacity: u8) -> Hsla {
        match self {
            Self::Graphite => color,
            Self::Glass => color.opacity(
                f32::from(opacity.clamp(
                    AppearanceSettings::MIN_OPACITY,
                    AppearanceSettings::MAX_OPACITY,
                )) / 100.,
            ),
        }
    }

    pub(crate) fn apply(
        self,
        app: &mut TerminalWindow,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<TerminalWindow>,
    ) {
        app.frame.system_material = self;
        // An opacity edit can leave the effective material unchanged.
        cx.notify();
        let next = self.requested(app.frame.appearance);
        crate::theme::apply_overlay_material(next, cx);
        if app.frame.material != next {
            app.frame.material = next;
            window.set_background_appearance(next.appearance());
        }
    }

    pub fn appearance(self) -> WindowBackgroundAppearance {
        match self {
            Self::Graphite => WindowBackgroundAppearance::Opaque,
            Self::Glass => WindowBackgroundAppearance::Blurred,
        }
    }

    pub fn shell(self, roles: &Roles) -> Hsla {
        match self {
            Self::Graphite => roles.surface_base,
            Self::Glass => transparent_black(),
        }
    }

    pub fn panel(self, roles: &Roles) -> Hsla {
        match self {
            Self::Graphite => roles.surface,
            Self::Glass => roles.glass_tint,
        }
    }
}

/// Use a transparent Base root only for this window, never for dialogs or the global theme.
pub fn open_workspace(
    geometry: WindowGeometry,
    cx: &mut App,
) -> Task<gpui_kit::Result<WindowHandle<Root>>> {
    #[cfg(target_os = "macos")]
    let observer = macos::DisplayObserver::new();
    #[cfg(target_os = "macos")]
    let system = observer
        .as_ref()
        .map_or(Material::Graphite, macos::DisplayObserver::current);
    #[cfg(not(target_os = "macos"))]
    let system = Material::Graphite;
    let preferences = crate::settings::preferences();
    let initial = system.requested(preferences.appearance);
    crate::theme::apply_overlay_material(initial, cx);

    let mut options = app::window_bounds(geometry, cx);
    options.window_background = initial.appearance();
    cx.open_window(options, move |window, cx| {
        // Register quit handling before the first shell can be spawned.
        app::install_quit_path(cx);
        let view = cx.new(|cx| {
            let mut workspace = TerminalWindow::new(window, geometry, cx);
            workspace.frame.material = initial;
            workspace.frame.system_material = system;
            workspace.apply_display_preferences(preferences, window, cx);
            #[cfg(target_os = "macos")]
            if let Some(observer) = observer {
                workspace.frame.display_watch = Some(observer.watch(window, cx));
            }
            workspace
        });
        cx.new(|cx| {
            let root = Root::new(view, window, cx);
            if cfg!(target_os = "macos") {
                root.bg(transparent_black())
            } else {
                root
            }
        })
    })
}

#[cfg(target_os = "macos")]
mod macos {
    use block2::RcBlock;
    use gpui_kit::{Context, Task, Window};
    use objc2::{
        rc::Retained,
        runtime::{NSObjectProtocol, ProtocolObject},
        MainThreadMarker,
    };
    use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
    use objc2_foundation::NSNotificationCenter;

    use super::{Material, TerminalWindow};

    pub(super) struct DisplayObserver {
        center: Retained<NSNotificationCenter>,
        token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
        changes: async_channel::Receiver<()>,
    }

    impl DisplayObserver {
        pub(super) fn new() -> Option<Self> {
            MainThreadMarker::new()?;
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            let (wake, changes) = async_channel::bounded(1);
            // Coalesce bursts. Never call GPUI or retain the notification from
            // a Cocoa callback; the UI task reads the latest settings instead.
            let callback = RcBlock::new(move |_| {
                let _ = wake.try_send(());
            });
            // SAFETY: this is the public AppKit display notification on the
            // workspace center. No object filter or delivery queue is borrowed;
            // the copied block captures only a thread-safe channel sender.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                    None,
                    &callback,
                )
            };
            Some(Self {
                center,
                token,
                changes,
            })
        }

        pub(super) fn current(&self) -> Material {
            let workspace = NSWorkspace::sharedWorkspace();
            resolve(
                workspace.accessibilityDisplayShouldReduceTransparency(),
                workspace.accessibilityDisplayShouldIncreaseContrast(),
            )
        }

        pub(super) fn watch(
            self,
            window: &mut Window,
            cx: &mut Context<TerminalWindow>,
        ) -> Task<()> {
            cx.spawn_in(window, async move |view, cx| {
                while self.changes.recv().await.is_ok() {
                    let next = self.current();
                    if view
                        .update_in(cx, |app, window, cx| next.apply(app, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
        }
    }

    impl Drop for DisplayObserver {
        fn drop(&mut self) {
            // SAFETY: the retained token belongs to this exact center. Drop
            // unregisters it once when the window's observer task is canceled.
            unsafe { self.center.removeObserver((*self.token).as_ref()) };
        }
    }

    fn resolve(reduce_transparency: bool, increase_contrast: bool) -> Material {
        if reduce_transparency || increase_contrast {
            Material::Graphite
        } else {
            Material::Glass
        }
    }

    #[test]
    fn either_accessibility_setting_requires_solid_panels() {
        assert_eq!(resolve(false, false), Material::Glass);
        assert_eq!(resolve(true, false), Material::Graphite);
        assert_eq!(resolve(false, true), Material::Graphite);
        assert_eq!(resolve(true, true), Material::Graphite);
    }
}
