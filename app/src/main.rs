//! The native build's entry point.
//!
//! Three of gpui-kit's real entry points and nothing else: `application` opens
//! the platform, `init` initialises the layers, and `open_window` builds a
//! window over a [`TerminalWindow`].
//!
//! [`TerminalWindow`]: muster_native::app::TerminalWindow

use gpui_kit::{App, AppContext, Window};

use muster_native::app::{self, TerminalWindow};

/// The lock is acquired before GPUI starts, so no application window can own this alert.
fn report_startup_error(error: &str) {
    eprintln!("muster: {error}");
    #[cfg(target_os = "macos")]
    {
        // Pass the error as data, never as AppleScript source.
        let _ = std::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display alert \"Muster couldn’t start\" message (item 1 of argv) as critical",
                "-e",
                "end run",
                "--",
                error,
            ])
            .status();
    }
    #[cfg(target_os = "linux")]
    {
        let title = "Muster couldn’t start";
        if std::process::Command::new("/usr/bin/zenity")
            .args(["--error", "--no-markup", "--title", title, "--text", error])
            .status()
            .is_err()
        {
            let _ = std::process::Command::new("/usr/bin/kdialog")
                .args(["--title", title, "--error", error])
                .status();
        }
    }
}

fn main() {
    // This stack guard outlives GPUI's quit callbacks and their final writer
    // flush. OS process death also releases it, without stale PID recovery.
    // Before anything that can log: without a sink installed, every record
    // the terminal and the window emit is discarded.
    muster_native::logging::install();
    let instance = match muster_core::navigation::NativeInstanceLock::acquire() {
        Ok(instance) => instance,
        Err(error) => {
            report_startup_error(&error);
            std::process::exit(1);
        }
    };
    muster_native::logging::enable_file_log(&instance);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            // The toolkit's elastic scroll wrapper stretches the diff and the
            // document past their ends with a fast scroll, and keeps the wheel
            // while it does, which reads as a second scroll moving the whole
            // panel. Reduced motion stops that stretch, and the app's other
            // animations with it; docs/scroll-bounce-candidate.md says why
            // this is a candidate and how to undo it.
            cx.set_reduce_motion(true);
            muster_native::terminal::install_keys(cx);
            muster_native::theme::install(cx);
            // macOS only, and before any window exists: the menu bar is set once
            // for the application, and the About item it carries is answered by
            // the same `init` the window below is.
            #[cfg(target_os = "macos")]
            muster_native::menus::install(cx);
            // Before any window exists: the sidebar's family has to be registered
            // before the first frame asks for it, or GPUI answers with a fallback.
            app::load_fonts(cx);
            // The window's own size, as its own file keeps it: the window opens
            // at it, and it is the size the window comes back to.
            let geometry = app::restored_geometry();
            let window = gpui_kit::open_window(
                app::window_bounds(geometry, cx),
                cx,
                move |window: &mut Window, cx: &mut App| {
                    // Before the window exists: a quit that arrives while the shell
                    // is spawning has to find somebody already holding it.
                    app::install_quit_path(cx);
                    cx.new(|cx| TerminalWindow::new(window, geometry, cx))
                },
            );
            // The window opens on a later tick, so its failure cannot be
            // answered here by an `expect`. A window that never opens leaves
            // an app nobody can see and nobody can quit, so the failure is
            // reported and the app ends.
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    log::error!("the main window did not open: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
