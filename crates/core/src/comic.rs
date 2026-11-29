//! Undoable comic and manga raster tools backed by [`sumi_clip::comic`]:
//! speech balloons, divided panel frames, and monochrome/tinted screentones.

use sumi_clip::{
    ComicImage,
    comic::{self, Balloon, BalloonShape, Rect},
};
use sumi_engine::document::LayerId;
use sumi_engine::geom::IRect;

use crate::layer_ops::{mask_part, mask_rect};
use crate::{CanvasSession, State};

/// Outline shape of a comic speech balloon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComicBalloonShape {
    /// Elliptical speech balloon.
    Ellipse,
    /// Rounded-rectangle balloon, matching CSP's default speech balloon.
    Rounded,
}

impl From<ComicBalloonShape> for BalloonShape {
    fn from(shape: ComicBalloonShape) -> Self {
        match shape {
            ComicBalloonShape::Ellipse => BalloonShape::Ellipse,
            ComicBalloonShape::Rounded => BalloonShape::Rounded,
        }
    }
}

/// Parameters for drawing a speech balloon onto a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComicBalloonSpec {
    pub shape: ComicBalloonShape,
    /// `[x, y, width, height]` in canvas pixels.
    pub bounds: [f32; 4],
    /// Optional `[x, y]` tail tip in canvas pixels.
    pub tail: Option<[f32; 2]>,
    /// Straight RGBA8 fill colour.
    pub fill: [u8; 4],
    /// Straight RGBA8 outline colour.
    pub stroke_color: [u8; 4],
    /// Outline width in canvas pixels; `<= 0.0` disables the outline.
    pub stroke_width: f32,
}

/// Parameters for drawing a divided comic panel grid onto a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComicFrameSpec {
    /// Outer `[x, y, width, height]` frame area in canvas pixels.
    pub bounds: [f32; 4],
    pub rows: u32,
    pub cols: u32,
    pub gutter: f32,
    pub thickness: f32,
    /// Straight RGBA8 frame border colour.
    pub color: [u8; 4],
}

/// Parameters for drawing a halftone/screentone dot pattern onto a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComicScreentoneSpec {
    /// `[x, y, width, height]` area in canvas pixels.
    pub bounds: [f32; 4],
    pub angle_deg: f32,
    pub spacing: f32,
    pub dot_ratio: f32,
    pub tone: u8,
    /// Straight RGBA8 dot colour.
    pub color: [u8; 4],
}

fn sanitize_dim(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn bounds_to_irect(bounds: [f32; 4], pad: f32, tail: Option<[f32; 2]>) -> IRect {
    let x = sanitize_coord(bounds[0]);
    let y = sanitize_coord(bounds[1]);
    let w = sanitize_dim(bounds[2]);
    let h = sanitize_dim(bounds[3]);
    let p = sanitize_dim(pad).ceil();

    let mut min_x = x - p;
    let mut min_y = y - p;
    let mut max_x = x + w + p;
    let mut max_y = y + h + p;

    if let Some([tx, ty]) = tail {
        let tx = sanitize_coord(tx);
        let ty = sanitize_coord(ty);
        min_x = min_x.min(tx - p - 2.0);
        min_y = min_y.min(ty - p - 2.0);
        max_x = max_x.max(tx + p + 2.0);
        max_y = max_y.max(ty + p + 2.0);
    }

    IRect::new(
        min_x.floor() as i32,
        min_y.floor() as i32,
        max_x.ceil() as i32,
        max_y.ceil() as i32,
    )
}

/// Composites a straight-RGBA comic raster `overlay` onto `dst` (premultiplied RGBA8), respecting
/// optional selection mask `taken` and `alpha_lock`.
fn composite_straight_onto_premul(
    dst: &mut [u8],
    overlay: &[u8],
    taken: Option<&[u8]>,
    alpha_lock: bool,
) {
    for (i, (d, s)) in dst
        .chunks_exact_mut(4)
        .zip(overlay.chunks_exact(4))
        .enumerate()
    {
        let (Some(&sr_u8), Some(&sg_u8), Some(&sb_u8), Some(&sa_u8)) =
            (s.first(), s.get(1), s.get(2), s.get(3))
        else {
            continue;
        };
        if sa_u8 == 0 {
            continue;
        }
        let k = taken.map_or(1.0, |m| f32::from(m.get(i).copied().unwrap_or(0)) / 255.0);
        if k <= 0.0 {
            continue;
        }
        let sa = (f32::from(sa_u8) / 255.0) * k;
        let inv = 1.0 - sa;
        let (Some(&dr_u8), Some(&dg_u8), Some(&db_u8), Some(&da_u8)) =
            (d.first(), d.get(1), d.get(2), d.get(3))
        else {
            continue;
        };

        let (out_r, out_g, out_b, out_a) = if alpha_lock {
            let da = f32::from(da_u8) / 255.0;
            let fill_r = f32::from(sr_u8) * da;
            let fill_g = f32::from(sg_u8) * da;
            let fill_b = f32::from(sb_u8) * da;
            (
                fill_r * sa + f32::from(dr_u8) * inv,
                fill_g * sa + f32::from(dg_u8) * inv,
                fill_b * sa + f32::from(db_u8) * inv,
                f32::from(da_u8),
            )
        } else {
            (
                f32::from(sr_u8) * sa + f32::from(dr_u8) * inv,
                f32::from(sg_u8) * sa + f32::from(dg_u8) * inv,
                f32::from(sb_u8) * sa + f32::from(db_u8) * inv,
                sa * 255.0 + f32::from(da_u8) * inv,
            )
        };

        let fill = [out_r, out_g, out_b, out_a];
        for (c, v) in d.iter_mut().zip(fill) {
            *c = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn apply_comic_op<F>(
    st: &mut State,
    id: LayerId,
    step_name: &str,
    area: IRect,
    render: F,
) -> bool
where
    F: FnOnce(&mut ComicImage, f32, f32),
{
    let Some(layer) = st.doc.layer(id).cloned() else { return false };
    if st.doc.is_locked(id) || layer.drawn_from_data() {
        return false;
    }

    let (w, h) = (st.doc.width(), st.doc.height());
    let canvas_rect = IRect::from_size(w, h);
    let mask = st.reach_selection();
    let selected = mask.as_ref().map_or(Some(canvas_rect), mask_rect);
    let painted = if layer.alpha_lock { st.painted_box(id) } else { Some(canvas_rect) };

    let Some(rect) = selected
        .zip(painted)
        .map(|(a, b)| a.intersect(b).intersect(area))
        .filter(|r| !r.is_empty())
    else {
        return false;
    };

    let (rw, rh) = (rect.width(), rect.height());
    if rw == 0 || rh == 0 {
        return false;
    }

    let Some(mut pixels) = st.layer_part(id, rect) else { return false };
    let mut overlay = ComicImage::new(rw, rh);
    render(&mut overlay, -rect.x0 as f32, -rect.y0 as f32);

    let taken = mask.as_ref().map(|m| mask_part(m, rect));
    composite_straight_onto_premul(&mut pixels, &overlay.data, taken.as_deref(), layer.alpha_lock);

    if let Some(canvas) = st.canvas.as_mut() {
        canvas.name_next_step(step_name);
    }
    st.rewrite_layer(id, rect, pixels);
    true
}

impl CanvasSession {
    /// Draws a speech balloon onto layer `id` within any active selection, as one undo step.
    pub fn apply_comic_balloon(&self, id: u64, spec: ComicBalloonSpec) -> bool {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let pad = sanitize_dim(spec.stroke_width) + 2.0;
        let area = bounds_to_irect(spec.bounds, pad, spec.tail);
        let ok = apply_comic_op(st, LayerId(id), "comic balloon", area, |img, dx, dy| {
            let balloon = Balloon {
                shape: spec.shape.into(),
                bounds: Rect::new(
                    sanitize_coord(spec.bounds[0]) + dx,
                    sanitize_coord(spec.bounds[1]) + dy,
                    sanitize_dim(spec.bounds[2]),
                    sanitize_dim(spec.bounds[3]),
                ),
                tail: spec
                    .tail
                    .map(|[tx, ty]| (sanitize_coord(tx) + dx, sanitize_coord(ty) + dy)),
                fill: spec.fill,
                stroke: (spec.stroke_width > 0.0)
                    .then_some((spec.stroke_color, sanitize_dim(spec.stroke_width))),
            };
            comic::draw_balloon(img, &balloon);
        });
        if ok {
            self.shared.frame(st);
        }
        ok
    }

    /// Draws divided manga/comic panel borders onto layer `id` within any active selection, as one
    /// undo step.
    pub fn apply_comic_frames(&self, id: u64, spec: ComicFrameSpec) -> bool {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let thickness = if spec.thickness.is_finite() { spec.thickness.max(0.5) } else { 2.0 };
        let gutter = sanitize_dim(spec.gutter);
        let area = bounds_to_irect(spec.bounds, thickness + 2.0, None);
        let ok = apply_comic_op(st, LayerId(id), "comic frames", area, |img, dx, dy| {
            let bounds = Rect::new(
                sanitize_coord(spec.bounds[0]) + dx,
                sanitize_coord(spec.bounds[1]) + dy,
                sanitize_dim(spec.bounds[2]),
                sanitize_dim(spec.bounds[3]),
            );
            for panel in comic::divide_panels(bounds, spec.rows.max(1), spec.cols.max(1), gutter) {
                comic::draw_frame(img, panel, thickness, spec.color);
            }
        });
        if ok {
            self.shared.frame(st);
        }
        ok
    }

    /// Draws a halftone screentone dot pattern onto layer `id` within any active selection, as one
    /// undo step.
    pub fn apply_comic_screentone(&self, id: u64, spec: ComicScreentoneSpec) -> bool {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let area = bounds_to_irect(spec.bounds, 1.0, None);
        let angle = if spec.angle_deg.is_finite() { spec.angle_deg } else { 45.0 };
        let spacing = if spec.spacing.is_finite() { spec.spacing.max(2.0) } else { 8.0 };
        let dot_ratio = if spec.dot_ratio.is_finite() { spec.dot_ratio.clamp(0.05, 0.95) } else { 0.35 };
        let ok = apply_comic_op(st, LayerId(id), "screentone", area, |img, dx, dy| {
            let bounds = Rect::new(
                sanitize_coord(spec.bounds[0]) + dx,
                sanitize_coord(spec.bounds[1]) + dy,
                sanitize_dim(spec.bounds[2]),
                sanitize_dim(spec.bounds[3]),
            );
            comic::draw_screentone(img, bounds, angle, spacing, dot_ratio, spec.tone, spec.color);
        });
        if ok {
            self.shared.frame(st);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{pixel, session};

    fn layer_id(s: &CanvasSession) -> u64 {
        s.layers()[0].id
    }

    #[test]
    fn comic_balloon_draws_on_layer_and_supports_undo() {
        let Some(s) = session(128, 128) else { return };
        let id = layer_id(&s);
        let before = pixel(&s, 64, 64);

        let ok = s.apply_comic_balloon(
            id,
            ComicBalloonSpec {
                shape: ComicBalloonShape::Rounded,
                bounds: [24.0, 24.0, 80.0, 64.0],
                tail: Some([64.0, 110.0]),
                fill: [250, 20, 20, 255],
                stroke_color: [0, 0, 0, 255],
                stroke_width: 3.0,
            },
        );
        assert!(ok);
        let inside = pixel(&s, 64, 56);
        assert_ne!(inside, before);
        assert!(inside[0] > 200, "expected red balloon fill, got {inside:?}");

        assert_eq!(s.undo().as_deref(), Some("comic balloon"));
        assert_eq!(pixel(&s, 64, 56), before);
    }

    #[test]
    fn comic_frames_divides_and_draws_panel_borders() {
        let Some(s) = session(128, 128) else { return };
        let id = layer_id(&s);
        let before_corner = pixel(&s, 10, 10);

        let ok = s.apply_comic_frames(
            id,
            ComicFrameSpec {
                bounds: [10.0, 10.0, 108.0, 108.0],
                rows: 2,
                cols: 2,
                gutter: 8.0,
                thickness: 4.0,
                color: [10, 20, 220, 255],
            },
        );
        assert!(ok);
        let border = pixel(&s, 11, 11);
        assert_ne!(border, before_corner);
        assert!(border[2] > 180, "expected blue frame border, got {border:?}");

        assert_eq!(s.undo().as_deref(), Some("comic frames"));
        assert_eq!(pixel(&s, 11, 11), before_corner);
    }

    #[test]
    fn comic_screentone_respects_selection_mask() {
        let Some(s) = session(128, 128) else { return };
        let id = layer_id(&s);
        // Select only [16..64, 16..64]
        {
            let mut st = s.shared.lock();
            let mut mask = sumi_engine::selection::Mask::empty(128, 128);
            for y in 16..64 {
                for x in 16..64 {
                    mask.data[y * 128 + x] = 255;
                }
            }
            st.selection = Some(mask);
        }
        let outside_before = pixel(&s, 96, 96);

        let ok = s.apply_comic_screentone(
            id,
            ComicScreentoneSpec {
                bounds: [0.0, 0.0, 128.0, 128.0],
                angle_deg: 45.0,
                spacing: 6.0,
                dot_ratio: 0.7,
                tone: 255,
                color: [0, 0, 0, 255],
            },
        );
        assert!(ok);
        // Outside selection must stay untouched.
        assert_eq!(pixel(&s, 96, 96), outside_before);
        // At least one pixel inside the selection must be darkened by the screentone dots.
        let mut darkened = false;
        for y in 24..48 {
            for x in 24..48 {
                if pixel(&s, x, y) != outside_before {
                    darkened = true;
                    break;
                }
            }
        }
        assert!(darkened, "expected screentone dots inside selection");
    }
}
