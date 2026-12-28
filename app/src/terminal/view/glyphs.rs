//! Cell-bound terminal symbols. Only the bundled outlines are read here;
//! ordinary text, combining sequences and missing glyphs stay with GPUI.

use std::sync::LazyLock;

use gpui_kit::{fill, point, px, Bounds, ContentMask, Hsla, PathBuilder, Pixels, Point, Window};
use ttf_parser::{Face, OutlineBuilder};

static TEXT: LazyLock<Option<Face<'static>>> = LazyLock::new(|| {
    Face::parse(
        include_bytes!("../../../assets/fonts/FiraCode-Regular.ttf"),
        0,
    )
    .ok()
});
static ICONS: LazyLock<Option<Face<'static>>> =
    LazyLock::new(|| Face::parse(include_bytes!("../../../assets/fonts/NerdSymbols.ttf"), 0).ok());

pub(super) fn isolated(ch: char) -> bool {
    matches!(ch, '─'..='▟') || super::icon_family_for(ch).is_some()
}

fn separator(ch: char) -> bool {
    matches!(ch as u32, 0xe0b0..=0xe0cd | 0xe0d2..=0xe0d7)
}

/// Keep the native size and baseline when possible. Only shrink an icon if
/// its ink cannot fit even after shifting it inside the available space.
pub(super) fn fit_icon(
    ch: char,
    bounds: Bounds<Pixels>,
    size: Pixels,
    ascent: Pixels,
) -> Option<(Pixels, Point<Pixels>)> {
    let face = ICONS.as_ref()?;
    let glyph = face.glyph_index(ch)?;
    let ink = face.glyph_bounding_box(glyph)?;
    let em = f32::from(face.units_per_em());
    let scale = (size / em)
        .min(bounds.size.width / f32::from(ink.width().max(1)))
        .min(bounds.size.height / f32::from(ink.height().max(1)));
    let advance = scale * f32::from(face.glyph_hor_advance(glyph)?);
    let x = ((bounds.size.width - advance) / 2.)
        .max(scale * -f32::from(ink.x_min))
        .min(bounds.size.width - scale * f32::from(ink.x_max));
    let y = ascent
        .max(scale * f32::from(ink.y_max))
        .min(bounds.size.height + scale * f32::from(ink.y_min));
    Some((scale * em, bounds.origin + point(x, y)))
}

/// GPUI snaps quads but not paths. Snap the two edges independently using
/// the same half-towards-zero rule so adjacent cells share a device pixel edge.
fn snapped(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let snap = |p: Pixels| {
        let v = f32::from(p) * scale;
        px((v.abs() - 0.5).ceil().copysign(v) / scale)
    };
    Bounds::from_corners(bounds.origin.map(snap), bounds.bottom_right().map(snap))
}

/// Box junctions and Powerline caps have deliberate overshoot. Transform
/// the face's advance and line box, not each outline's bounding box: partial
/// blocks, corners and dashes must keep their positions within the cell.
pub(super) fn paint(
    ch: char,
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) -> Option<()> {
    let face = if separator(ch) {
        ICONS.as_ref()?
    } else if matches!(ch, '─'..='▟') {
        TEXT.as_ref()?
    } else {
        return None;
    };
    let glyph = face.glyph_index(ch)?;
    let bounds = snapped(bounds, window.scale_factor());
    let width = f32::from(face.glyph_hor_advance(glyph)?);
    let top = f32::from(face.ascender());
    let height = top - f32::from(face.descender());
    let map = |x: f32, y: f32| {
        bounds.origin
            + point(
                bounds.size.width * (x / width),
                bounds.size.height * ((top - y) / height),
            )
    };
    // The most common TUI borders and progress bars need just one opaque quad.
    if matches!(ch, '─'..='┃' | '▀'..='▐' | '▔' | '▕') {
        let ink = face.glyph_bounding_box(glyph)?;
        let start = map(f32::from(ink.x_min), f32::from(ink.y_max));
        let end = map(f32::from(ink.x_max), f32::from(ink.y_min));
        let pixel = px(1. / window.scale_factor());
        let left = start.x.max(bounds.left()).min(bounds.right() - pixel);
        let top = start.y.max(bounds.top()).min(bounds.bottom() - pixel);
        let right = end.x.min(bounds.right()).max(left + pixel);
        let bottom = end.y.min(bounds.bottom()).max(top + pixel);
        window.paint_quad(fill(
            Bounds::from_corners(point(left, top), point(right, bottom)),
            color,
        ));
        return Some(());
    }
    let mut outline = Outline {
        path: PathBuilder::fill(),
        map,
    };
    face.outline_glyph(glyph, &mut outline)?;
    let path = outline.path.build().ok()?;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_path(path, color)
    });
    Some(())
}

struct Outline<F> {
    path: PathBuilder,
    map: F,
}

impl<F: Fn(f32, f32) -> Point<Pixels>> OutlineBuilder for Outline<F> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((self.map)(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to((self.map)(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.curve_to((self.map)(x, y), (self.map)(x1, y1));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .cubic_bezier_to((self.map)(x, y), (self.map)(x1, y1), (self.map)(x2, y2));
    }

    fn close(&mut self) {
        self.path.close();
    }
}
