//! Static, bounded snapshots for binary review. Decode on the diff worker;
//! only an accepted request may retain textures in the window.
use crate::{document::picture_surface, theme::Roles};
use gpui_kit::{
    canvas,
    component::{
        button::{Button, ButtonVariants},
        Sizable, WindowExt,
    },
    div, point,
    prelude::FluentBuilder,
    px, size, App, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, Render, RenderImage,
    Size, Styled, Window,
};
use image::{DynamicImage, Frame, ImageDecoder, ImageReader};
use muster_core::navigation::ImageSources;
use std::{cell::Cell, io::Cursor, rc::Rc, sync::Arc};

const MAX_SIDE_BYTES: usize = 64 * 1024 * 1024;
const MAX_RETAINED_BYTES: usize = 2 * MAX_SIDE_BYTES;

struct Picture {
    label: String,
    image: Arc<RenderImage>,
    bytes: usize,
}

impl Picture {
    fn decode(side: &str, source: Vec<u8>) -> Option<Self> {
        let size = source.len();
        let mut reader = ImageReader::new(Cursor::new(source))
            .with_guessed_format()
            .ok()?;
        let format = reader
            .format()?
            .extensions_str()
            .first()?
            .to_ascii_uppercase();
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(MAX_SIDE_BYTES as u64);
        reader.limits(limits);
        let decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        let bytes = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if bytes == 0 || bytes > MAX_SIDE_BYTES || decoder.total_bytes() > MAX_SIDE_BYTES as u64 {
            return None;
        }
        // Compare the first frame, not two independently playing animations.
        let mut pixels = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2); // GPUI expects BGRA.
        }
        let size = if size < 1024 {
            format!("{size} B")
        } else {
            format!("{:.1} KiB", size as f64 / 1024.)
        };
        Some(Self {
            label: format!("{side} · {format} · {width} × {height} · {size}"),
            image: Arc::new(RenderImage::new([Frame::new(pixels)])),
            bytes,
        })
    }
}

type SourceIds = [Option<[u8; 32]>; 2];

pub(crate) enum ImageUpdate {
    Unchanged,
    Replace(Option<ImageComparison>),
}

pub(crate) struct ImageComparison {
    source_ids: SourceIds,
    pictures: Vec<Picture>,
    // None fits both sides. 1.0 maps one source pixel to one display pixel.
    zoom: Option<f32>,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl ImageComparison {
    pub(crate) fn source_ids(&self) -> SourceIds {
        self.source_ids
    }

    pub(crate) fn refresh(sources: ImageSources, previous: Option<SourceIds>) -> ImageUpdate {
        let ids = muster_core::navigation::image_source_ids(&sources);
        if previous == Some(ids) {
            return ImageUpdate::Unchanged;
        }
        ImageUpdate::Replace(Self::decode(sources, ids))
    }

    fn decode(sources: ImageSources, source_ids: SourceIds) -> Option<Self> {
        let pictures = match sources {
            [None, None] => return None,
            [None, Some(new)] => vec![Picture::decode("Added", new)?],
            [Some(old), None] => vec![Picture::decode("Deleted", old)?],
            [Some(old), Some(new)] => vec![
                Picture::decode("Before", old)?,
                Picture::decode("After", new)?,
            ],
        };
        Some(Self {
            source_ids,
            pictures,
            zoom: None,
            pan: Point::default(),
            drag: None,
        })
    }

    pub(crate) fn bytes(&self) -> usize {
        self.pictures.iter().map(|picture| picture.bytes).sum()
    }

    pub(crate) fn fits_with(&self, retained: usize) -> bool {
        self.bytes().saturating_add(retained) <= MAX_RETAINED_BYTES
    }

    pub(crate) fn retain(self, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.on_release(|images: &mut Self, cx| {
                for picture in images.pictures.drain(..) {
                    cx.drop_image(picture.image, None);
                }
            })
            .detach();
            self
        })
    }
}

impl ImageComparison {
    fn extent(&self) -> Size<Pixels> {
        let mut extent = size(px(0.), px(0.));
        for picture in &self.pictures {
            let pixels = picture.image.size(0);
            extent.width = extent.width.max(px(pixels.width.0 as f32));
            extent.height = extent.height.max(px(pixels.height.0 as f32));
        }
        extent
    }

    fn toolbar(
        &self,
        viewport: Rc<Cell<Size<Pixels>>>,
        expanded: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let extent = self.extent();
        let mut bar = div().flex().flex_wrap().items_center().gap_1().px_2();
        for (id, label, step) in [
            ("fit", "Fit", None),
            ("out", "−", Some(0.8)),
            ("actual", "100%", Some(1.)),
            ("in", "+", Some(1.25)),
        ] {
            let viewport = viewport.clone();
            bar = bar.child(
                Button::new(format!("image-{id}"))
                    .ghost()
                    .small()
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let old = this
                            .zoom
                            .unwrap_or_else(|| fit(viewport.get(), extent) * window.scale_factor());
                        this.zoom = match step {
                            None => None,
                            Some(1.) => Some(1.),
                            Some(factor) => Some((old * factor).clamp(0.001, 16384.)),
                        };
                        this.pan =
                            if let Some(new) = this.zoom.filter(|_| step != Some(1.) && old > 0.) {
                                clamp_pan(
                                    this.pan * (new / old),
                                    viewport.get(),
                                    extent,
                                    new / window.scale_factor(),
                                )
                            } else {
                                Point::default()
                            };
                        cx.notify();
                        window.refresh();
                    })),
            );
        }
        bar.when_some(self.zoom.filter(|z| *z != 1.), |bar, z| {
            bar.child(div().text_sm().child(format!("{:.1}%", z * 100.)))
        })
        .when(!expanded, |bar| {
            bar.child(
                Button::new("image-fullscreen")
                    .ghost()
                    .small()
                    .label("Full screen")
                    .on_click(cx.listener(|_, _, window, cx| {
                        let images = cx.entity();
                        let enter = !window.is_fullscreen();
                        if enter {
                            window.toggle_fullscreen();
                        }
                        window.open_dialog(cx, move |dialog, window, _| {
                            let images = images.clone();
                            dialog
                                .centered()
                                .w(window.viewport_size().width)
                                .p_0()
                                .content(move |content, window, cx| {
                                    content.child(
                                        images
                                            .update(cx, |images, cx| images.body(true, window, cx)),
                                    )
                                })
                                .on_close(move |_, window, _| {
                                    if enter && window.is_fullscreen() {
                                        window.toggle_fullscreen();
                                    }
                                })
                        });
                    })),
            )
        })
    }

    fn viewport(
        &self,
        picture: &Picture,
        index: usize,
        measured: Rc<Cell<Size<Pixels>>>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let extent = self.extent();
        let zoom = self.zoom;
        let pan = self.pan;
        let viewport = measured.clone();
        let image = picture.image.clone();
        let drawing = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                viewport.set(bounds.size);
                let scale =
                    zoom.map_or_else(|| fit(bounds.size, extent), |z| z / window.scale_factor());
                let pixels = image.size(0);
                let offset = clamp_pan(
                    pan,
                    bounds.size,
                    size(px(pixels.width.0 as f32), px(pixels.height.0 as f32)),
                    scale,
                );
                let drawn = size(
                    px(pixels.width.0 as f32 * scale),
                    px(pixels.height.0 as f32 * scale),
                );
                let full = Bounds {
                    origin: bounds.origin
                        + point(
                            (bounds.size.width - drawn.width) / 2.,
                            (bounds.size.height - drawn.height) / 2.,
                        )
                        + offset,
                    size: drawn,
                };
                let visible = bounds.intersect(&full);
                if visible.size.width > px(0.)
                    && visible.size.height > px(0.)
                    && let Err(error) = window.paint_image(
                        visible,
                        full,
                        Default::default(),
                        image.clone(),
                        0,
                        false,
                    )
                {
                    log::warn!("Could not paint comparison image: {error}");
                }
            },
        )
        .size_full();

        div()
            .size_full()
            .when_some(zoom, |body, zoom| {
                body.cursor(gpui_kit::CursorStyle::OpenHand)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.drag = Some(event.position);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                this.drag = None;
                                return;
                            }
                            if let Some(last) = this.drag {
                                this.drag = Some(event.position);
                                this.pan = clamp_pan(
                                    this.pan + (event.position - last),
                                    measured.get(),
                                    extent,
                                    zoom / window.scale_factor(),
                                );
                                cx.notify();
                                window.refresh();
                            }
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
            })
            .child(picture_surface(
                format!("diff-picture-{index}"),
                drawing,
                None,
            ))
    }

    fn body(&self, expanded: bool, window: &Window, cx: &Context<Self>) -> gpui_kit::AnyElement {
        let roles = Roles::of(cx);
        let viewport = Rc::new(Cell::new(Size::default()));
        let height = if expanded {
            (window.viewport_size().height - window.rem_size() * 9.).max(px(1.))
        } else {
            window.rem_size() * 22.
        };
        div()
            .w_full()
            .py_2()
            .child(self.toolbar(viewport.clone(), expanded, cx))
            .child(
                div()
                    .flex()
                    .w_full()
                    .children(self.pictures.iter().enumerate().map(|(index, picture)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .px_2()
                                    .text_sm()
                                    .text_color(roles.text_muted)
                                    .child(picture.label.clone()),
                            )
                            .child(div().w_full().h(height).child(self.viewport(
                                picture,
                                index,
                                viewport.clone(),
                                cx,
                            )))
                    })),
            )
            .into_any_element()
    }
}

fn fit(view: Size<Pixels>, extent: Size<Pixels>) -> f32 {
    (view.width / extent.width).min(view.height / extent.height)
}

fn clamp_pan(
    pan: Point<Pixels>,
    view: Size<Pixels>,
    extent: Size<Pixels>,
    scale: f32,
) -> Point<Pixels> {
    let limit = |delta: Pixels, span: Pixels| {
        let edge = (span / 2.).max(px(0.));
        delta.clamp(-edge, edge)
    };
    point(
        limit(pan.x, extent.width * scale - view.width),
        limit(pan.y, extent.height * scale - view.height),
    )
}

impl Render for ImageComparison {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.body(false, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_and_pan_keep_the_comparison_in_view() {
        let view = size(px(400.), px(300.));
        let extent = size(px(800.), px(400.));
        let drag = point(px(500.), px(-200.));
        assert_eq!(fit(view, extent), 0.5);
        assert_eq!(clamp_pan(drag, view, extent, 0.5), Point::default());
        assert_eq!(clamp_pan(drag, view, extent, 1.), point(px(200.), px(-50.)));
    }

    #[test]
    fn image_comparison_preserves_sides_and_bounds_retained_pixels() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(3, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let decode = |sources| match ImageComparison::refresh(sources, None) {
            ImageUpdate::Replace(images) => images,
            ImageUpdate::Unchanged => panic!("no previous images"),
        };
        let comparison = decode([Some(png.clone()), Some(png.clone())]).unwrap();
        assert!(comparison.pictures[0]
            .label
            .starts_with("Before · PNG · 3 × 2 · "));
        assert!(comparison.pictures[1]
            .label
            .starts_with("After · PNG · 3 × 2 · "));
        assert_eq!(comparison.bytes(), 48);
        assert!(!comparison.fits_with(MAX_RETAINED_BYTES - 47));
        assert!(decode([Some(png.clone()), Some(vec![0])]).is_none());
        assert!(decode([None, Some(png.clone())]).unwrap().pictures[0]
            .label
            .starts_with("Added"));
        assert!(decode([Some(png), None]).unwrap().pictures[0]
            .label
            .starts_with("Deleted"));
    }
}
