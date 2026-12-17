//! G01: native compositing probe. No workspace, preferences, session or service startup.
//! Pass --smoke for a bounded platform-window check. This measures frame
//! delivery, not whether the compositor actually blurred the desktop.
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

/// Exercise the actual platform window, without activating a user's
/// workspace or capturing other windows. Never force a blur on Linux or
/// override a macOS accessibility setting.
fn smoke(lab: gpui_kit::Entity<Lab>, window: &Window) {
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
        let initial = window.viewport_size();
        let scale = window.scale_factor();
        lab.update(cx, |lab, cx| {
            lab.material = requested;
            window.set_background_appearance(requested.appearance());
            cx.notify();
        });
        window.on_next_frame(move |window, cx| {
            let unchanged = window.viewport_size() == initial && window.scale_factor() == scale;
            lab.update(cx, |lab, cx| {
                lab.material = Material::Graphite;
                window.set_background_appearance(lab.material.appearance());
                cx.notify();
            });
            window.on_next_frame(move |window, cx| {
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
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let mut options = app::window_bounds(WindowGeometry::default(), cx);
            options.app_id = Some("dev.muster.glass-lab".into());
            if let Some(bar) = &mut options.titlebar {
                bar.title = Some("Muster Lab".into());
            }
            let automatic = std::env::args_os().any(|arg| arg == "--smoke");
            if automatic {
                // A hidden or sleeping display may never deliver a frame.
                // Bound only the automated probe; manual comparison stays open.
                let timeout = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(8));
                cx.spawn(async move |_| {
                    timeout.await;
                    eprintln!("Muster Lab: timed out waiting for the native frame sequence");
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
                    smoke(lab.clone(), window);
                }
                cx.new(|cx| Root::new(lab, window, cx).bg(transparent_black()))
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
