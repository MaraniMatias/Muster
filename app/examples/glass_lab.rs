//! G01: native compositing probe. No workspace, preferences, session or service startup.
//! Pass --smoke for a bounded platform-window check. This measures frame
//! delivery, not whether the compositor actually blurred the desktop.
use std::{cell::Cell, rc::Rc};

use gpui_kit::base::Root;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    TitleBar,
};
use gpui_kit::{
    div, px, transparent_black, AppContext, Context, IntoElement, ParentElement, Render, Styled,
    Window,
};
use muster_core::window::WindowGeometry;
use muster_native::{app, material::Material, theme};

struct Lab {
    material: Material,
}

impl Render for Lab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let roles = theme::Roles::of(cx);
        let title = match self.material {
            Material::Graphite => "Muster Lab   /   Graphite",
            Material::Glass => "Muster Lab   /   Blur requested",
        };
        let mut sample = div()
            .flex_1()
            .h_full()
            .bg(roles.content)
            .text_color(roles.content_text)
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_3()
            .child("Opaque control")
            .child("Move the window across a patterned background.")
            .child("Only the title bar and side panels should change.");
        if cfg!(target_os = "macos") {
            sample = sample.child(
                Button::new("switch-material")
                    .primary()
                    .label(match self.material {
                        Material::Graphite => "Test native blur",
                        Material::Glass => "Restore Graphite",
                    })
                    .on_click(cx.listener(|lab, _, window, cx| {
                        lab.material = match lab.material {
                            Material::Graphite => Material::Glass,
                            Material::Glass => Material::Graphite,
                        };
                        window.set_background_appearance(lab.material.appearance());
                        cx.notify();
                    })),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(roles.text)
            .bg(self.material.shell(&roles))
            .child(
                TitleBar::new()
                    .h(px(32.))
                    .bg(self.material.panel(&roles))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(240.))
                            .bg(self.material.panel(&roles))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child("Workspaces")
                            .child(div().text_color(roles.text_muted).child("feat/quick-find"))
                            .child(div().rounded_md().p_2().bg(roles.selected).child("nvim"))
                            .child(
                                div()
                                    .text_color(roles.status.warning)
                                    .child("Pi   ·   Blocked"),
                            ),
                    )
                    .child(sample)
                    .child(
                        div()
                            .w(px(240.))
                            .bg(self.material.panel(&roles))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child("Changes")
                            .child("quick_find.rs")
                            .child(div().text_color(roles.text_muted).child("core/src/files")),
                    ),
            )
    }
}

/// An occluded window can get a startup draw but no display ticks. Wait
/// for presentation before touching the material, and never restart the
/// sequence on subsequent changes of visibility.
fn when_visible(window: &Window, start: impl FnOnce(&Window) + 'static) {
    if window.is_visible() {
        start(window);
        return;
    }
    let mut pending = Some(start);
    window
        .observe_window_visibility(move |visibility, window, _| {
            if visibility.is_visible()
                && let Some(start) = pending.take()
            {
                start(window);
            }
        })
        .detach();
}

/// Check the connection GPUI actually opened, not the intended desktop
/// from XDG_SESSION_TYPE. XWayland is an X11 connection.
fn smoke_backend(option: &str, connected: &str) -> Result<(), String> {
    let expected = match option {
        "--smoke" => None,
        "--smoke=x11" => Some("X11"),
        "--smoke=wayland" => Some("Wayland"),
        _ => return Err("expected --smoke, --smoke=x11 or --smoke=wayland".into()),
    };
    if let Some(name) = expected
        && connected != name
    {
        return Err(format!("expected {name}, connected to {connected}"));
    }
    if connected == "headless" {
        return Err("a graphical session is required".into());
    }
    Ok(())
}

/// Exercise the actual platform window, without activating a user's
/// workspace or capturing other windows. Never force a blur on Linux or
/// override a macOS accessibility setting.
fn smoke(lab: gpui_kit::Entity<Lab>, window: &Window, progress: Rc<Cell<Option<u8>>>) {
    progress.set(Some(0));
    #[cfg(target_os = "macos")]
    let requested = {
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        if workspace.accessibilityDisplayShouldReduceTransparency()
            || workspace.accessibilityDisplayShouldIncreaseContrast()
        {
            Material::Graphite
        } else {
            Material::Glass
        }
    };
    #[cfg(not(target_os = "macos"))]
    let requested = Material::Graphite;

    window.on_next_frame(move |window, cx| {
        progress.set(Some(1));
        let initial = window.viewport_size();
        let scale = window.scale_factor();
        lab.update(cx, |lab, cx| {
            lab.material = requested;
            window.set_background_appearance(requested.appearance());
            cx.notify();
        });
        window.on_next_frame(move |window, cx| {
            progress.set(Some(2));
            let unchanged = window.viewport_size() == initial && window.scale_factor() == scale;
            lab.update(cx, |lab, cx| {
                lab.material = Material::Graphite;
                window.set_background_appearance(lab.material.appearance());
                cx.notify();
            });
            window.on_next_frame(move |window, cx| {
                progress.set(Some(3));
                let stable = unchanged && window.viewport_size() == initial && window.scale_factor() == scale;
                let visible = window.is_visible();
                eprintln!("Muster Lab: pid={} Graphite -> {requested:?} -> Graphite, size={initial:?}, scale={scale}, stable={stable}, visible={visible}", std::process::id());
                if !stable || !visible {
                    std::process::exit(1);
                }
                cx.quit();
            });
        });
    });
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            theme::install_palette(cx, 14.);
            app::load_fonts(cx);
            let option = std::env::args_os().skip(1).find(|arg| arg.as_encoded_bytes().starts_with(b"--smoke"));
            let automatic = option.is_some();
            if let Some(option) = option {
                let backend = match cx.compositor_name() {
                    "" => std::env::consts::OS,
                    name => name,
                };
                if let Err(error) = smoke_backend(&option.to_string_lossy(), backend) {
                    eprintln!("Muster Lab: {error}");
                    std::process::exit(1);
                }
                eprintln!("Muster Lab: backend={backend}");
            }
            let frames = Rc::new(Cell::new(None));
            let closed_at = frames.clone();
            cx.on_window_closed(move |cx, _| {
                if automatic && closed_at.get() != Some(3) {
                    eprintln!("Muster Lab: window closed before the smoke check finished");
                    std::process::exit(1);
                }
                cx.quit();
            }).detach();
            let mut options = app::window_bounds(WindowGeometry::default(), cx);
            options.app_id = Some("dev.muster.glass-lab".into());
            if let Some(bar) = &mut options.titlebar {
                bar.title = Some("Muster Lab".into());
            }
            if automatic {
                let frames = frames.clone();
                // A hidden or sleeping display may never deliver a frame.
                // Bound only the automated probe; manual comparison stays open.
                let timeout = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(8));
                cx.spawn(async move |_| {
                    timeout.await;
                    match frames.get() {
                        None => eprintln!("Muster Lab: no visible window within 8s. Retry on an awake desktop with the window uncovered."),
                        Some(count) => eprintln!("Muster Lab: timed out after {count}/3 native frames"),
                    }
                    std::process::exit(1);
                })
                .detach();
            }
            // Same root as gpui_kit::open_window, styled before its first frame.
            // The component plugin and the shared editor background stay intact.
            let opened = cx.open_window(options, move |window, cx| {
                let lab = cx.new(|_| Lab {
                    material: Material::Graphite,
                });
                if automatic {
                    let probe = lab.clone();
                    // Wait until GPUI has installed the root and registered
                    // the window before requesting platform frames.
                    window.defer(cx, move |window, cx| {
                        cx.activate(false);
                        window.activate_window();
                        when_visible(window, move |window| smoke(probe, window, frames));
                    });
                }
                cx.new(|cx| {
                    let root = Root::new(lab, window, cx);
                    if cfg!(target_os = "macos") {
                        root.bg(transparent_black())
                    } else {
                        root
                    }
                })
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("Could not open the material probe: {error}");
                    if automatic {
                        std::process::exit(1);
                    }
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unexpected_connection_is_not_a_linux_pass() {
        assert!(smoke_backend("--smoke", "macos").is_ok());
        assert!(smoke_backend("--smoke", "headless").is_err());
        assert!(smoke_backend("--smoke=x11", "X11").is_ok());
        assert!(smoke_backend("--smoke=wayland", "Wayland").is_ok());
        assert!(smoke_backend("--smoke=wayland", "X11").is_err());
        assert!(smoke_backend("--smoke=x11", "Wayland").is_err());
        assert!(smoke_backend("--smoke=wayland", "macos").is_err());
        assert!(smoke_backend("--smoke=unknown", "X11").is_err());
    }

    #[gpui_kit::test]
    fn smoke_waits_for_visibility_and_starts_only_once(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{EmptyView, WindowVisibility};
        for initial in [WindowVisibility::Hidden, WindowVisibility::Visible] {
            let handle = cx.add_window(|_, _| EmptyView);
            cx.simulate_window_visibility_change(handle.into(), initial);
            let calls = Rc::new(Cell::new(0));
            let counter = calls.clone();
            handle
                .update(cx, |_, window, _| {
                    when_visible(window, move |window| {
                        assert!(window.is_visible());
                        counter.set(counter.get() + 1);
                    });
                })
                .unwrap();
            assert_eq!(calls.get(), u8::from(initial.is_visible()));
            for state in [
                WindowVisibility::Visible,
                WindowVisibility::Hidden,
                WindowVisibility::Visible,
            ] {
                cx.simulate_window_visibility_change(handle.into(), state);
                assert_eq!(calls.get(), 1);
            }
        }
    }

    #[gpui_kit::test]
    fn lab_shell_contrast_and_opaque_control(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install_palette(cx, 14.);
            let roles = theme::Roles::of(cx);
            assert_eq!(roles.content.a, 1.);
            assert_eq!(Material::Graphite.shell(&roles).a, 1.);
            let tint = Material::Glass.panel(&roles);
            assert!(tint.a > 0. && tint.a < 1.);
            for color in [0xffffff, 0x000000, 0xff00ff, 0x00ffff] {
                let surface = theme::over(gpui_kit::rgb(color).into(), tint);
                for ink in [roles.text, roles.text_muted, roles.status.warning] {
                    assert!(theme::contrast(ink, surface) >= 4.5, "{color:x} {ink:?}");
                }
            }
        });
    }
}
