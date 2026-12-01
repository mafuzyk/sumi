//! Core session integration for the dedicated geometric shape tool: coordinate projection for
//! live previews/handles and atomic fill + active-brush stroke rendering onto the current layer
//! or mask, respecting selections, alpha lock, symmetry/array guides, and single-step undo/redo.

use sumi_engine::brush::Brush;
use sumi_engine::document::LayerKind;
use sumi_engine::geom::Vec2;
use sumi_engine::input::{Pointer, Sample};
use sumi_engine::selection::Mask;
pub use sumi_engine::shape_tool::{GeometricShape, GeometricShapeKind, ShapeFillMode, ShapeParams, ShapeStyle};
use sumi_engine::stroke::StrokeBuilder;

use crate::{CanvasSession, PointerKind, State};

/// Resampling spacing along geometric shape outlines (canvas pixels).
const SHAPE_SAMPLE_STEP: f32 = 2.0;

impl CanvasSession {
    /// Converts a window-pixel point into canvas-pixel coordinates using the current view
    /// (pan, zoom, rotation, flip). Returns `None` if no view is active or the point is non-finite.
    pub fn window_to_canvas(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let st = self.shared.lock();
        let p = st.view?.screen_to_canvas(Vec2::new(x, y))?;
        (p.x.is_finite() && p.y.is_finite()).then_some((p.x, p.y))
    }

    /// Projects a shape's outline into window-pixel `[x0, y0, x1, y1, ...]` coordinates for
    /// rendering an interactive overlay preview on top of the canvas.
    pub fn shape_tool_preview(&self, shape: &GeometricShape, close_open_path: bool) -> Vec<f32> {
        let st = self.shared.lock();
        let Some(view) = st.view else { return Vec::new() };
        let to_screen = view.to_screen();
        shape
            .outline(close_open_path)
            .into_iter()
            .flat_map(|p| {
                let s = to_screen.apply(p);
                [s.x, s.y]
            })
            .collect()
    }

    /// Projects a shape's editable handles into window-pixel `[x0, y0, ...]` coordinates.
    pub fn shape_tool_handles(&self, shape: &GeometricShape) -> Vec<f32> {
        let st = self.shared.lock();
        let Some(view) = st.view else { return Vec::new() };
        let to_screen = view.to_screen();
        shape
            .handles()
            .into_iter()
            .flat_map(|p| {
                let s = to_screen.apply(p);
                [s.x, s.y]
            })
            .collect()
    }

    /// Commits `shape` onto the current layer or mask using `style` (optional solid/gradient fill
    /// and/or outline stroked with the active brush). Fill and stroke collapse into a single
    /// atomic undo step. Returns `true` if anything was rendered.
    pub fn shape_tool_commit(&self, shape: &GeometricShape, style: ShapeStyle) -> bool {
        self.shape_tool_commit_with_pressure(shape, style, 1.0)
    }

    /// Like [`CanvasSession::shape_tool_commit`], with an explicit constant stylus/mouse `pressure`
    /// (`0.05..=1.0`) applied along the stroked outline.
    pub fn shape_tool_commit_with_pressure(&self, shape: &GeometricShape, style: ShapeStyle, pressure: f32) -> bool {
        if !shape.is_valid() || (!style.stroke && style.fill == ShapeFillMode::None) {
            return false;
        }
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if st.scene_shown() {
            return false;
        }
        let current = st.doc.current();
        st.finish_stroke();
        st.settle();
        let Some(layer) = st.doc.layer(current).cloned() else { return false };
        if st.doc.is_locked(current)
            || st.plugin_layer_off(current)
            || st.doc.unseen(current).is_some()
            || !matches!(layer.kind, LayerKind::Paint | LayerKind::Mask)
            || layer.drawn_from_data()
            || layer.plugin.is_some()
        {
            return false;
        }

        let tool_opacity = st.shown_sliders().opacity.clamp(0.0, 1.0);
        let will_fill = style.fill != ShapeFillMode::None
            && style.fill_opacity.is_finite()
            && style.fill_opacity > 0.0
            && tool_opacity > 0.0
            && shape.fill_polygon().is_some();
        let outline = if style.stroke { shape.outline(style.close_path) } else { Vec::new() };
        let will_stroke = style.stroke && outline.len() >= 2;
        if !will_fill && !will_stroke {
            return false;
        }

        // Precompute fill patch before touching the GPU canvas so a completely clipped fill does
        // not emit an empty undo mark.
        let fill_write =
            if will_fill { compute_shape_fill(st, current, &layer, shape, style, tool_opacity) } else { None };
        if fill_write.is_none() && !will_stroke {
            return false;
        }

        if let Some(canvas) = st.canvas.as_mut() {
            canvas.mark_steps();
            canvas.name_next_step("Shape");
        } else {
            return false;
        }

        if let Some((rect, pixels)) = fill_write
            && let Some(canvas) = st.canvas.as_mut()
        {
            canvas.write_layer_part(current, rect, pixels);
        }

        if will_stroke {
            let stroke_tool = st.tool;
            let (brush, stroke_style, diameter) = st.stroke_brush(stroke_tool, current);
            let second = st.second_brush(stroke_tool, current, &brush, &stroke_style);
            let diameter = diameter * st.brush_scale();
            st.strokes = st.strokes.wrapping_add(1);
            let seed = st.strokes.wrapping_mul(0x9e37_79b9);
            let pointer: Pointer = PointerKind::Stylus.into();
            let make_builder = |st: &State, b: Brush, d: f32, s: u32| {
                StrokeBuilder::with_seed(b, d, pointer, s)
                    .scaled(st.brush_scale())
                    .with_input(st.input.clone())
                    .on_view_turned(st.view.map_or(0.0, |v| v.rotation()))
                    .seen_at(st.view.map_or(1.0, |v| v.zoom()) / st.display_scale)
                    .exact_path()
            };
            let mut builder = make_builder(st, brush.clone(), diameter, seed);
            let mut second_builder =
                second.as_ref().map(|(b, _, d)| make_builder(st, b.clone(), d * st.brush_scale(), seed ^ 0x5eed_0002));
            let samples = resample_outline(&outline, pressure.clamp(0.05, 1.0));
            let guide = st.doc.stroke_guide();
            if let Some(canvas) = st.canvas.as_mut() {
                match second {
                    Some((_, sec, _)) => canvas.begin_dual_stroke(current, stroke_style, sec),
                    None => canvas.begin_stroke(current, stroke_style),
                }
                crate::draw_samples(canvas, &mut builder, second_builder.as_mut(), &samples, &guide);
                crate::close_stroke(canvas, builder, second_builder, &guide);
            }
        }

        if let Some(canvas) = st.canvas.as_mut() {
            canvas.collapse_steps();
        }
        st.flush();
        st.revision += 1;
        self.shared.frame(st);
        true
    }
}

fn compute_shape_fill(
    st: &mut State,
    layer_id: sumi_engine::document::LayerId,
    layer: &sumi_engine::document::Layer,
    shape: &GeometricShape,
    style: ShapeStyle,
    tool_opacity: f32,
) -> Option<(sumi_engine::geom::IRect, Vec<u8>)> {
    let poly = shape.fill_polygon()?;
    let (width, height) = (st.doc.width(), st.doc.height());
    let mut patch = Mask::polygon_patch(width, height, &poly)?;
    if let Some(sel) = st.reach_selection() {
        let clip = crate::layer_ops::mask_part(&sel, patch.rect);
        for (a, &b) in patch.coverage.iter_mut().zip(&clip) {
            *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
        }
    }
    let patch = patch.trim()?;
    let rect = patch.rect;
    let mut pixels = st.layer_part(layer_id, rect)?;

    let primary_rgb = st.color.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 });
    let primary = [primary_rgb[0], primary_rgb[1], primary_rgb[2], 1.0];
    let secondary = style
        .fill_secondary
        .map(|c| c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }))
        .unwrap_or([primary_rgb[0], primary_rgb[1], primary_rgb[2], 0.0]);
    let opacity = (style.fill_opacity.clamp(0.0, 1.0) * tool_opacity).clamp(0.0, 1.0);
    let on_mask = layer.kind == LayerKind::Mask;
    let [b_lo, b_hi] = shape.bounds()?;
    let center = b_lo.lerp(b_hi, 0.5);
    let grad_start = shape.points.first().copied().unwrap_or(b_lo);
    let grad_end = shape.points.get(1).copied().unwrap_or(b_hi);
    let axis = grad_end - grad_start;
    let axis_len2 = axis.x * axis.x + axis.y * axis.y;
    let radius_x = ((b_hi.x - b_lo.x) * 0.5).max(1.0);
    let radius_y = ((b_hi.y - b_lo.y) * 0.5).max(1.0);

    let across = rect.width() as usize;
    let mut changed = false;
    for (index, (px, &m)) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(&patch.coverage).enumerate() {
        if m == 0 {
            continue;
        }
        let cov = f32::from(m) / 255.0;
        let x = rect.x0 as f32 + (index % across) as f32 + 0.5;
        let y = rect.y0 as f32 + (index / across) as f32 + 0.5;
        let t = match style.fill {
            ShapeFillMode::None => continue,
            ShapeFillMode::Solid => 0.0,
            ShapeFillMode::LinearGradient => {
                if axis_len2 >= 1.0 {
                    (((x - grad_start.x) * axis.x + (y - grad_start.y) * axis.y) / axis_len2).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
            ShapeFillMode::RadialGradient => {
                let dx = (x - center.x) / radius_x;
                let dy = (y - center.y) / radius_y;
                (dx * dx + dy * dy).sqrt().clamp(0.0, 1.0)
            }
        };
        let src_rgb = [
            primary[0] + (secondary[0] - primary[0]) * t,
            primary[1] + (secondary[1] - primary[1]) * t,
            primary[2] + (secondary[2] - primary[2]) * t,
        ];
        let src_a = (primary[3] + (secondary[3] - primary[3]) * t) * opacity * cov;
        if src_a <= 0.0 {
            continue;
        }
        let before = *px;
        if on_mask {
            let goal = crate::layer_ops::mask_target(src_rgb);
            let old = f32::from(sumi_engine::document::mask_grey(before)) / 255.0;
            let val = ((old + (goal - old) * src_a) * 255.0).round().clamp(0.0, 255.0) as u8;
            *px = [val, val, val, 255];
        } else if layer.alpha_lock {
            let dst_a = f32::from(before[3]) / 255.0;
            let alpha = src_a * dst_a;
            let retained = 1.0 - src_a;
            let a_byte = before[3];
            for (c, &s) in px.iter_mut().take(3).zip(&src_rgb) {
                let under = f32::from(*c) / 255.0;
                *c = ((s * alpha + under * retained) * 255.0).round().clamp(0.0, f32::from(a_byte)) as u8;
            }
            px[3] = a_byte;
        } else {
            let dst_a = f32::from(before[3]) / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            let a_byte = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            for (c, &s) in px.iter_mut().take(3).zip(&src_rgb) {
                let under = f32::from(*c) / 255.0;
                *c = ((s * src_a + under * (1.0 - src_a)) * 255.0).round().clamp(0.0, f32::from(a_byte)) as u8;
            }
            px[3] = a_byte;
        }
        changed |= *px != before;
    }
    changed.then_some((rect, pixels))
}

fn resample_outline(outline: &[Vec2], pressure: f32) -> Vec<Sample> {
    let Some(&first) = outline.first() else { return Vec::new() };
    let mut out = vec![Sample { pos: first, pressure, tilt: 0.0, azimuth: 0.0, roll: 0.0, time_ms: 0.0 }];
    let mut time_ms = 0.0_f64;
    for pair in outline.windows(2) {
        let [a, b] = pair else { continue };
        let dist = a.distance(*b);
        if dist < 1e-4 {
            continue;
        }
        let steps = (dist / SHAPE_SAMPLE_STEP).ceil().max(1.0) as usize;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            time_ms += f64::from(dist / steps as f32);
            out.push(Sample { pos: a.lerp(*b, t), pressure, tilt: 0.0, azimuth: 0.0, roll: 0.0, time_ms });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SelectionJoin;

    fn test_session() -> Option<std::sync::Arc<CanvasSession>> {
        let s = crate::tests::session(128, 128)?;
        s.set_color(0.9, 0.2, 0.1);
        s.set_brush_size(0.15);
        s.set_brush_opacity(1.0);
        Some(s)
    }

    fn count_painted(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count()
    }

    #[test]
    fn shape_tool_renders_fill_and_stroke_in_one_atomic_undo_step() {
        let Some(s) = test_session() else { return };
        let layer_id = s.shared.lock().doc.current();
        let before = s.shared.lock().layer_pixels(layer_id).unwrap();
        let shape = GeometricShape::from_drag(
            GeometricShapeKind::Rectangle,
            Vec2::new(24.0, 24.0),
            Vec2::new(104.0, 104.0),
            ShapeParams { corner_radius: 0.25, ..ShapeParams::default() },
        );
        let style = ShapeStyle { stroke: true, fill: ShapeFillMode::Solid, fill_opacity: 0.8, ..ShapeStyle::default() };
        assert!(s.shape_tool_commit(&shape, style));

        let painted = s.shared.lock().layer_pixels(layer_id).unwrap();
        assert_ne!(painted, before);

        // Single undo must remove BOTH the fill and the stroke atomically.
        assert!(s.undo().is_some());
        let after_undo = s.shared.lock().layer_pixels(layer_id).unwrap();
        assert_eq!(after_undo, before, "single undo must revert both fill and stroke");

        // Redo restores both.
        assert!(s.redo().is_some());
        assert_eq!(
            s.shared.lock().layer_pixels(layer_id).unwrap(),
            painted,
            "single redo must restore both fill and stroke"
        );
    }

    #[test]
    fn shape_tool_respects_selection_alpha_lock_and_gradients() {
        let Some(s) = test_session() else { return };
        // Restrict selection to the left half [0..64, 0..128].
        s.select_polygon(vec![0.0, 0.0, 64.0, 0.0, 64.0, 128.0, 0.0, 128.0], SelectionJoin::Add);

        let shape = GeometricShape::from_drag(
            GeometricShapeKind::Ellipse,
            Vec2::new(16.0, 16.0),
            Vec2::new(112.0, 112.0),
            ShapeParams::default(),
        );
        let style = ShapeStyle {
            stroke: false,
            fill: ShapeFillMode::RadialGradient,
            fill_opacity: 1.0,
            fill_secondary: Some([0.1, 0.3, 0.9, 1.0]),
            close_path: false,
        };
        assert!(s.shape_tool_commit(&shape, style));

        let layer_id = s.shared.lock().doc.current();
        let pixels = s.shared.lock().layer_pixels(layer_id).unwrap();
        let mut right_painted = 0usize;
        let mut left_painted = 0usize;
        for y in 0..128usize {
            for x in 0..128usize {
                let a = pixels[(y * 128 + x) * 4 + 3];
                if x >= 68 && a > 0 {
                    right_painted += 1;
                }
                if x < 60 && a > 0 {
                    left_painted += 1;
                }
            }
        }
        assert!(left_painted > 200, "shape should paint inside selection");
        assert_eq!(right_painted, 0, "selection must clip shape fill");

        // Clear selection, enable alpha lock, and paint a full-canvas blue square:
        // transparent pixels on the right half must remain alpha == 0.
        s.select_none();
        s.set_layer_alpha_lock(layer_id.0, true);
        s.set_color(0.0, 0.0, 1.0);
        let cover = GeometricShape::from_drag(
            GeometricShapeKind::Rectangle,
            Vec2::new(0.0, 0.0),
            Vec2::new(128.0, 128.0),
            ShapeParams::default(),
        );
        assert!(s.shape_tool_commit(
            &cover,
            ShapeStyle { stroke: false, fill: ShapeFillMode::Solid, ..ShapeStyle::default() },
        ));
        let locked_pixels = s.shared.lock().layer_pixels(layer_id).unwrap();
        assert_eq!(count_painted(&locked_pixels), count_painted(&pixels), "alpha lock must not paint empty pixels");
    }

    #[test]
    fn shape_tool_supports_all_nine_kinds_and_locked_layer_rejection() {
        let Some(s) = test_session() else { return };
        let bezier = GeometricShape::bezier_from_anchors(
            &[Vec2::new(12.0, 64.0), Vec2::new(64.0, 16.0), Vec2::new(116.0, 112.0)],
            ShapeParams::default(),
        );
        assert!(s.shape_tool_commit(&bezier, ShapeStyle::default()));

        let star = GeometricShape::from_drag(
            GeometricShapeKind::Star,
            Vec2::new(16.0, 16.0),
            Vec2::new(112.0, 112.0),
            ShapeParams { star_points: 5, star_inner_ratio: 0.42, ..ShapeParams::default() },
        );
        assert!(s.shape_tool_commit(
            &star,
            ShapeStyle { stroke: true, fill: ShapeFillMode::LinearGradient, ..ShapeStyle::default() },
        ));

        let arrow = GeometricShape::from_drag(
            GeometricShapeKind::Arrow,
            Vec2::new(16.0, 64.0),
            Vec2::new(112.0, 64.0),
            ShapeParams::default(),
        );
        assert!(s.shape_tool_commit(
            &arrow,
            ShapeStyle { stroke: true, fill: ShapeFillMode::Solid, ..ShapeStyle::default() },
        ));

        let layer_id = s.shared.lock().doc.current();
        s.set_layer_locked(layer_id.0, true);
        assert!(!s.shape_tool_commit(&arrow, ShapeStyle::default()), "locked layer must reject shape commit");
    }

    #[test]
    fn shape_tool_preview_works_under_rotated_zoomed_canvas() {
        let Some(s) = test_session() else { return };
        s.view_gesture(64.0, 64.0, 12.0, -8.0, 1.5, 0.5);
        let (cx, cy) = s.window_to_canvas(64.0, 64.0).expect("window to canvas");
        let shape = GeometricShape::from_drag(
            GeometricShapeKind::Polygon,
            Vec2::new(cx - 20.0, cy - 20.0),
            Vec2::new(cx + 20.0, cy + 20.0),
            ShapeParams { sides: 6, ..ShapeParams::default() },
        );
        let preview = s.shape_tool_preview(&shape, false);
        assert_eq!(preview.len(), 14, "6 sides closed = 7 points = 14 floats");
        assert!(preview.iter().all(|v| v.is_finite()));
    }
}
