# 03 · Compositing, platform support and fallback

[Guide](README.md) · [Visual tokens](04-design.md) · [Settings](09-dialogs.md) · [Gates](12-decisions.md)

## Source findings, not runtime proof

At the baseline, [the manifest](../../app/Cargo.toml) uses GPUI Kit 0.13.0. Its default backend is `gpui-pre`. Confirm the actual feature graph for each target using the [lockfile](../../Cargo.lock) and `rustup run 1.100.1 cargo tree --locked -p muster -e features`. The presence of another backend in the lockfile is not evidence it is active.

- [Window options](../../app/src/app.rs): `window_bounds` explicitly requests `WindowBackgroundAppearance::Opaque`. A transparent title bar on macOS is not a translucent workspace. `window_frame` leaves Linux decorations to the window manager; retain this and the reasoning in [decisions](../decisions.md).
- The locked `gpui-pre-macos` 0.3.16 source, `src/window.rs`, implements `set_background_appearance` and a blurred `NSVisualEffectView` with `UnderWindowBackground` and `BehindWindow`. That is a candidate for a native background effect, not a promise of a specific Apple glass control, refraction or macOS 26-only API. Keep the project's macOS 15 deployment target.
- `gpui-pre-linux` 0.3.16, `src/linux/wayland/window.rs`, can request `ext-background-effect` or the KDE blur path in compatible environments. A Wayland session variable alone does not establish compositor support or active blur. On X11, `set_background_appearance` updates transparency; do not infer blur from an alpha channel.
- The [vendored component root](../../vendor/gpui-component-0.13.0/src/root.rs) applies `cx.theme().tokens.background` in `WindowState::style`. The app paints `roles.surface_base` on `workspace-root`. [Theme](../../app/src/theme.rs) ties `theme.background`, the background token, editor background and multiple tests together. Removing just the sidebar fill cannot reveal a desktop hidden by either ancestor.

## Decision table

Apply constraints before user preference. **Capability proven** means both native support and a verified safe composition path. **Unknown** is not yes.

| Condition, first match wins | Effective output | Reason to surface in Settings |
| --- | --- | --- |
| Graphite explicitly selected | Opaque native window and solid chrome | User choice |
| Reduce Transparency enabled, increased contrast requires solidity, or accessibility state unreliable | Graphite | System accessibility or unverified system settings |
| Root cannot be isolated, backend unknown, headless, unsupported platform, failed setup | Graphite | Material unavailable |
| Mac, Automatic or Glass, capability proven | Native blur under tinted shell | Supported on this Mac |
| Linux, Automatic | Graphite | Linux default |
| Linux, explicit Glass | Graphite until separate Wayland experiment passes, then only on confirmed compatible systems | Availability depends on compositor |
| Any unresolved case | Graphite | Safe fallback |

Automatic and Glass request native blur only on macOS with a working display observer and neither accessibility override. Keep the persisted request unchanged during fallback. Unsupported platforms stay solid.

## G01 · Reversible feasibility experiment

Use a single test window in the [lab](00-isolation.md). Test the baseline, opaque Graphite, then a candidate. Do not change profiles or check in a permanent debug switch.

1. **Inventory fills.** Trace the native host, toolkit root, component window border, `workspace-root`, title bar, resizable group, panels, list backgrounds and body. For each record fill, alpha, owner, corner clipping and whether it also serves a field or editor. Inspect the component's supported public customization before assuming an override exists.
2. **Verify native effect.** In a lab-only branch change test `WindowBackgroundAppearance::Blurred` on a known-safe Mac. Keep the existing titlebar and traffic-light coordinates. Compare a flat background and a high-frequency, synthetic checkerboard behind the window. Movement must change the broad tint without legible detail or a desktop capture. A solid screen at this step may simply prove an opaque ancestor.
3. **Isolate the shell.** Prefer a supported, scoped root/surface customization. Prove that the editor, base controls, popovers, input fields, modal backdrop and second window retain correct colors. Do not solve the root problem by setting every background token transparent, replacing the toolkit root, editing the pinned component, adding private AppKit calls or removing token-equality tests. If no supported seam exists, stop D01, document the blocking layer and propose a separately reviewed upstream solution.
4. **Tint once.** Each panel and the title bar paint one chrome tint above the clear root. The work area does not stack another tint over it: only the active work surface paints its own background. Keep empty states, modal controls and rendered previews solid. Respect explicit terminal backgrounds. Check the source gutter, partial cells and scroll limits.
5. **Verify accessibility.** Identify a supported way to read system Reduce Transparency and contrast state and react to changes on the main/UI thread. Confirm initial state before showing translucent chrome. When transparency becomes forbidden, paint solid chrome immediately, even if native effect removal needs a later window recreation. Do not recreate a live terminal to do it. If state cannot be observed reliably, keep Graphite.
6. **Verify lifecycle.** Drag across monitors, maximize, enter and exit fullscreen, sleep/wake, deactivate and reactivate, and launch a second window. Confirm no solid first-frame flash after setup, no untinted gaps and no detached resize handles. Ensure the first click can still type into the chosen session.
7. **Record the result.** Attach OS/build, scale, backend, setting state, native option, layers modified, paired captures, contrast readings, terminal grid dimensions and performance delta. Report **pass**, **blocked** or **untested** per platform, not one global yes.

### Standalone A/B probe

[glass_lab](../../app/examples/glass_lab.rs) is an example target, not an option in Muster. It uses the component plugin and the same window geometry defaults, fonts and palette, with a transparent Base root only on macOS, like the workspace. Its center is an opaque sample, not a running terminal. It never constructs TerminalWindow or loads user preferences. The optional `--smoke` mode checks macOS display restrictions before requesting blur. It advances through three frames, reports size, scale and visibility, then quits. Linux stays Graphite. A successful round trip is not evidence of the compositor's visual output.

From the isolated lab worktree:

```sh
rustup run 1.100.1 cargo test --locked -p muster --example glass_lab --target-dir target/glass-lab
rustup run 1.100.1 cargo build --locked -p muster --example glass_lab --target-dir target/glass-lab
target/glass-lab/debug/examples/glass_lab
# Bounded frame check; keep the probe window visible on an awake display.
target/glass-lab/debug/examples/glass_lab --smoke
```

The eight-second deadline includes waiting for a visible window. A hidden
window can receive one startup draw without further display ticks. The
automated check now starts once, on first visibility. No visible window,
an incomplete frame sequence and an early close all fail the check. Do
not record them as a successful fallback or a visual comparison.

Start with a synthetic backdrop. Graphite should be independent of the backdrop. On macOS only, with transparency allowed, choose **Test native blur**. The title confirms a request, not its success. Drag over contrasting regions, then select **Restore Graphite**. Compare the same screen position. Capture whether the shell is blurred, unchanged or merely translucent, whether detail leaks through the center, and whether restoration leaves artifacts. If system accessibility requires solid surfaces, stay in Graphite. Linux exposes only the opaque sample. Close the window to quit. Passing the synthetic contrast check does not establish the native result.

For Linux, [verify both connections](11-validation.md#linux-native-checks).
The probe checks GPUI's active connection, not just an environment variable.

### Failure policy

If capability disappears, make the shell opaque first. Avoid repeated failed requests each frame. Do not approximate blur with wallpaper screenshots, CPU filters, translucent text or custom animation loops. Never rely on a user's wallpaper for contrast. The Graphite route must be testable on the Mac even if all Linux checks are unavailable.

For the optional Wayland experiment, require evidence with and without the relevant compositor protocol, on a tiled and a floating window, including unsupported or disabled effects. If protocol presence cannot be distinguished through acceptable public APIs, keep Linux opaque. X11 remains Graphite. No new client-side Linux title controls or artificial shadow margins.
