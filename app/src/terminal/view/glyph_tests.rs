//! Exercise the production painter without a shell or user configuration.

use super::*;
use crate::terminal::TerminalCore;
use gpui_kit::test::TestWindowExt;
use gpui_kit::AppContext;
#[cfg(target_os = "macos")]
use gpui_kit::{size, HeadlessAppContext};

struct Sample {
    grid: Rc<TerminalSnapshot>,
    font_size: Pixels,
    measured: Rc<Cell<Option<CellSize>>>,
}

impl Render for Sample {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let grid = self.grid.clone();
        let measured = self.measured.clone();
        let font_size = self.font_size;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let frame = Frame {
                    palette: Palette::default(),
                    workspace_background: false,
                    style: TextStyle {
                        font_family: "Fira Code".into(),
                        font_size: font_size.into(),
                        ..Default::default()
                    },
                    bold_font_loaded: true,
                };
                let cell =
                    CellSize::measure(window.text_system(), &frame.style, font_size).unwrap();
                measured.set(Some(cell));
                frame.paint(
                    bounds,
                    FrameInput {
                        snapshot: &grid,
                        cell,
                        columns: 14,
                        rows: 6,
                        focus: FocusState {
                            focused: true,
                            window_active: true,
                        },
                        selection_range: None,
                        composition: "",
                    },
                    window,
                    cx,
                );
            },
        )
        .size_full()
    }
}

fn sample_grid() -> TerminalSnapshot {
    let mut core = TerminalCore::new(14, 6, 0);
    core.feed(
        concat!(
            "\x1b[?25l\r\n",
            "▎│┃█ ┌──┐\r\n",
            "▎│┃█ │  │\r\n",
            "\x1b[34m▎│┃█\x1b[0m └──┘\r\n",
            "▎│┃█ A\u{f15b}B\u{f0001}C\u{e0b0}\u{e0b2}",
        )
        .as_bytes(),
    );
    TerminalSnapshot {
        rows: core.visible_rows(),
        cursor: core.cursor(),
        modes: core.modes(),
        graphics: Vec::new(),
        selection: None,
        selection_range: None,
        title: None,
        alt_screen: false,
        mouse_tracking: false,
        display_offset: 0,
        history_size: 0,
        background: None,
        prompt_anchor: None,
    }
}

#[gpui_kit::test]
fn gutter_quads_share_device_edges_at_each_display_scale(cx: &mut gpui_kit::TestAppContext) {
    let measured = Rc::new(Cell::new(None));
    let output = measured.clone();
    let handle = cx.add_window(move |_, _| Sample {
        grid: Rc::new(sample_grid()),
        font_size: px(13.),
        measured: output,
    });
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_window_scale_factor_change(handle.into(), scale);
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let cell = measured.get().unwrap();
            let bars: Vec<_> = window
                .painted_quads()
                .into_iter()
                .map(|quad| quad.bounds)
                .filter(|b| {
                    b.left().0 == 0. && b.size.width.0 <= f32::from(cell.width) * scale / 2.
                })
                .collect();
            assert_eq!(bars.len(), 4);
            for pair in bars.windows(2) {
                assert_eq!(pair[0].bottom(), pair[1].top(), "scale={scale}");
                assert_eq!(pair[0].right(), pair[1].right(), "scale={scale}");
            }
        })
        .unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the macOS offscreen renderer"]
fn stacked_gutter_marks_have_no_seams_or_overhang() {
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::app::load_fonts(cx);
        crate::theme::install_palette(cx, 14.);
    });
    let grid = Rc::new(sample_grid());
    for font_size in (9..=32).map(|s| s as f32).chain([13.01, 18.25]) {
        let measured = Rc::new(Cell::new(None));
        let handle = cx
            .open_window(size(px(300.), px(260.)), |_, cx| {
                cx.new(|_| Sample {
                    grid: grid.clone(),
                    font_size: px(font_size),
                    measured: measured.clone(),
                })
            })
            .unwrap()
            .into();
        for scale in [1., 1.25, 1.5, 2.] {
            cx.simulate_window_scale_factor_change(handle, scale);
            cx.run_until_parked();
            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
            let image = cx.capture_screenshot(handle).unwrap();
            let cell = measured.get().unwrap();
            let width = f32::from(cell.width) * scale;
            let height = f32::from(cell.height) * scale;
            let edge = |v: f32| (v - 0.5).ceil() as u32;
            let background = image.get_pixel(0, 0);
            let expected = (font_size * 2400. / 1950.).ceil();
            assert_eq!(cell.height, px(expected), "font={font_size} scale={scale}");
            // Both icon planes, their text neighbours and the two Powerline caps.
            for column in 5..12 {
                let xs = edge(width * column as f32)..edge(width * (column + 1) as f32);
                let has_ink = |y| xs.clone().any(|x| image.get_pixel(x, y) != background);
                assert!(
                    (edge(height * 4.)..edge(height * 5.)).any(has_ink),
                    "missing column={column} font={font_size} scale={scale}"
                );
                assert!(
                    !(edge(height * 5.)..edge(height * 6.)).any(has_ink),
                    "overhang column={column} font={font_size} scale={scale}"
                );
            }
            for column in [0, 1, 2, 3] {
                let start = edge(column as f32 * width);
                let end = edge((column + 1) as f32 * width);
                for y in 0..edge(height * 6.) {
                    let painted = (start..end).any(|x| image.get_pixel(x, y) != background);
                    if painted {
                        // Compare to solid ink, not just to the background: a
                        // faint antialiased line between two cells is a seam too.
                        let solid = image.get_pixel(edge(width * 3.5), y);
                        assert!((start..end).any(|x| image.get_pixel(x, y) == solid));
                    }
                    assert_eq!(
                        painted,
                        (edge(height)..edge(height * 5.)).contains(&y),
                        "font={font_size} scale={scale} column={column} y={y} cell={cell:?}"
                    );
                }
            }
        }
    }
}
