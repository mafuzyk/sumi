//! Dedicated geometric shape tool: direct creation and handle editing of lines, polylines,
//! cubic Bézier curves, ellipses/circles, rectangles (with rounded corners), triangles, regular
//! polygons, stars, and arrows. Produces both stroke outlines and closed fill polygons.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::geom::Vec2;

/// Shape primitives supported by the dedicated geometric shape tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GeometricShapeKind {
    Line,
    Polyline,
    Bezier,
    #[default]
    Ellipse,
    Rectangle,
    Triangle,
    Polygon,
    Star,
    Arrow,
}

impl GeometricShapeKind {
    pub const ALL: [Self; 9] = [
        Self::Line,
        Self::Polyline,
        Self::Bezier,
        Self::Ellipse,
        Self::Rectangle,
        Self::Triangle,
        Self::Polygon,
        Self::Star,
        Self::Arrow,
    ];

    /// True for multi-point path tools placed vertex-by-vertex (Polyline, Bezier) rather than
    /// a single start-to-end drag.
    pub const fn is_multi_point(self) -> bool {
        matches!(self, Self::Polyline | Self::Bezier)
    }

    /// True when the primitive naturally forms an open path.
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Line | Self::Polyline | Self::Bezier)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Polyline => "Polyline",
            Self::Bezier => "Bezier",
            Self::Ellipse => "Ellipse",
            Self::Rectangle => "Rectangle",
            Self::Triangle => "Triangle",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
            Self::Arrow => "Arrow",
        }
    }
}

/// Interior fill mode for a geometric shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeFillMode {
    #[default]
    None,
    Solid,
    LinearGradient,
    RadialGradient,
}

/// Visual rendering options for committing a geometric shape onto a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeStyle {
    /// Draw the shape outline with the active brush.
    pub stroke: bool,
    /// Fill the shape interior (ignored for `Line` or degenerate paths).
    pub fill: ShapeFillMode,
    /// Additional opacity multiplier for the interior fill (0..=1).
    pub fill_opacity: f32,
    /// Optional secondary RGBA colour (`0..=1`, straight alpha) for gradient fills. When `None`,
    /// gradients fade from the active colour to transparent.
    pub fill_secondary: Option<[f32; 4]>,
    /// Close an open `Polyline` or `Bezier` path back to its first point.
    pub close_path: bool,
}

impl Default for ShapeStyle {
    fn default() -> Self {
        Self { stroke: true, fill: ShapeFillMode::None, fill_opacity: 1.0, fill_secondary: None, close_path: false }
    }
}

/// Tunable geometric parameters for a [`GeometricShape`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeParams {
    /// Rounded-rectangle corner radius as a fraction of half the shortest side (`0.0..=1.0`).
    pub corner_radius: f32,
    /// Side count for [`GeometricShapeKind::Polygon`] (`3..=24`).
    pub sides: u32,
    /// Outer point count for [`GeometricShapeKind::Star`] (`3..=24`).
    pub star_points: u32,
    /// Inner-to-outer radius ratio for [`GeometricShapeKind::Star`] (`0.1..=0.9`).
    pub star_inner_ratio: f32,
    /// Head length as a fraction of arrow length (`0.15..=0.65`).
    pub arrow_head_ratio: f32,
    /// Shaft half-width relative to arrow head half-width (`0.15..=0.8`).
    pub arrow_shaft_ratio: f32,
    /// Constrain aspect ratio (1:1 circle/square/regular polygon, or 15° direction snap on Line/Arrow).
    pub constrain_aspect: bool,
    /// Snap angle or rotation to 15° (`PI / 12`) increments.
    pub snap_angle: bool,
    /// Extra rotation around shape center in radians.
    pub rotation: f32,
}

impl Default for ShapeParams {
    fn default() -> Self {
        Self {
            corner_radius: 0.0,
            sides: 6,
            star_points: 5,
            star_inner_ratio: 0.45,
            arrow_head_ratio: 0.34,
            arrow_shaft_ratio: 0.38,
            constrain_aspect: false,
            snap_angle: false,
            rotation: 0.0,
        }
    }
}

/// An editable geometric shape in canvas-pixel coordinates.
///
/// Point conventions:
/// - Drag shapes (`Line`, `Ellipse`, `Rectangle`, `Triangle`, `Polygon`, `Star`, `Arrow`): `[start, end]`.
/// - `Polyline`: vertices `[p0, p1, ...]`.
/// - `Bezier`: cubic Bézier chain `[a0, c0_out, c1_in, a1, c1_out, c2_in, a2, ...]` (`3*n + 1` points).
#[derive(Clone, Debug, PartialEq)]
pub struct GeometricShape {
    pub kind: GeometricShapeKind,
    pub points: Vec<Vec2>,
    pub params: ShapeParams,
}

const ANGLE_STEP: f32 = PI / 12.0; // 15°
const CURVE_STEPS: usize = 96;
const CORNER_STEPS: usize = 12;
const BEZIER_SPAN_STEPS: usize = 28;

impl GeometricShape {
    /// Creates a drag-based shape from `start` to `end` in canvas pixels, applying
    /// `params.constrain_aspect` and `params.snap_angle`.
    pub fn from_drag(kind: GeometricShapeKind, start: Vec2, end: Vec2, params: ShapeParams) -> Self {
        let start = sanitize(start);
        let end = constrain_drag_end(kind, start, sanitize(end), params.constrain_aspect, params.snap_angle);
        Self { kind, points: vec![start, end], params }
    }

    /// Creates a polyline shape from its vertices.
    pub fn polyline(vertices: Vec<Vec2>, params: ShapeParams) -> Self {
        let points = vertices.into_iter().filter(|p| p.is_finite()).collect();
        Self { kind: GeometricShapeKind::Polyline, points, params }
    }

    /// Creates a smooth cubic Bézier shape from anchor points, automatically generating balanced
    /// Catmull-Rom-style tangent handles along the chain.
    pub fn bezier_from_anchors(anchors: &[Vec2], params: ShapeParams) -> Self {
        let clean: Vec<Vec2> = anchors.iter().copied().filter(|p| p.is_finite()).collect();
        let mut nodes = Vec::new();
        if let Some(&first) = clean.first() {
            nodes.push(first);
            let n = clean.len();
            for i in 0..n.saturating_sub(1) {
                let Some(&a) = clean.get(i) else { break };
                let Some(&b) = clean.get(i + 1) else { break };
                let prev = i.checked_sub(1).and_then(|k| clean.get(k)).copied().unwrap_or(a);
                let next = clean.get(i + 2).copied().unwrap_or(b);
                let tan_a = (b - prev) * (1.0 / 6.0);
                let tan_b = (next - a) * (1.0 / 6.0);
                nodes.push(a + tan_a);
                nodes.push(b - tan_b);
                nodes.push(b);
            }
        }
        Self { kind: GeometricShapeKind::Bezier, points: nodes, params }
    }

    /// Adds a new anchor to a `Bezier` path, keeping smooth tangent handles on the previous anchor.
    pub fn push_bezier_anchor(&mut self, anchor: Vec2) {
        if self.kind != GeometricShapeKind::Bezier || !anchor.is_finite() {
            return;
        }
        if self.points.is_empty() {
            self.points.push(anchor);
            return;
        }
        let Some(&last_anchor) = self.points.last() else { return };
        if last_anchor.distance(anchor) < 0.5 {
            return;
        }
        let c1 = last_anchor.lerp(anchor, 1.0 / 3.0);
        let c2 = last_anchor.lerp(anchor, 2.0 / 3.0);
        self.points.push(c1);
        self.points.push(c2);
        self.points.push(anchor);
        // Rebalance the previous interior anchor so the curve stays smooth across segments.
        let count = self.points.len();
        if count >= 7 {
            let mid = count - 4;
            if let (Some(prev_a), Some(mid_a), Some(next_a)) =
                (self.points.get(mid - 3).copied(), self.points.get(mid).copied(), self.points.get(mid + 3).copied())
            {
                let tangent = (next_a - prev_a) * (1.0 / 6.0);
                if let Some(slot) = self.points.get_mut(mid - 1) {
                    *slot = mid_a - tangent;
                }
                if let Some(slot) = self.points.get_mut(mid + 1) {
                    *slot = mid_a + tangent;
                }
            }
        }
    }

    /// Appends a vertex to a `Polyline` shape (optionally snapping to 15° from the last vertex).
    pub fn push_polyline_vertex(&mut self, vertex: Vec2, snap_angle: bool) {
        if self.kind != GeometricShapeKind::Polyline || !vertex.is_finite() {
            return;
        }
        let pt = if snap_angle {
            if let Some(&prev) = self.points.last() { snap_direction(prev, vertex) } else { vertex }
        } else {
            vertex
        };
        if self.points.last().is_some_and(|last| last.distance(pt) < 0.5) {
            return;
        }
        self.points.push(pt);
    }

    /// True if the shape has enough non-degenerate geometry to render.
    pub fn is_valid(&self) -> bool {
        match self.kind {
            GeometricShapeKind::Line => {
                matches!((self.points.first(), self.points.get(1)), (Some(a), Some(b)) if a.distance(*b) >= 1.0)
            }
            GeometricShapeKind::Polyline => self.points.len() >= 2,
            GeometricShapeKind::Bezier => self.points.len() >= 4,
            _ => {
                matches!((self.points.first(), self.points.get(1)), (Some(a), Some(b)) if a.distance(*b) >= 1.0)
            }
        }
    }

    /// Sampled stroke outline in canvas coordinates. Closed shapes end on their starting point so
    /// the brush stroke closes cleanly.
    pub fn outline(&self, close_open_path: bool) -> Vec<Vec2> {
        match self.kind {
            GeometricShapeKind::Line => {
                let (Some(&a), Some(&b)) = (self.points.first(), self.points.get(1)) else {
                    return Vec::new();
                };
                vec![a, b]
            }
            GeometricShapeKind::Polyline => {
                let mut pts = self.points.clone();
                if close_open_path
                    && pts.len() >= 3
                    && let Some(&first) = pts.first()
                {
                    pts.push(first);
                }
                pts
            }
            GeometricShapeKind::Bezier => {
                let mut pts = sample_bezier(&self.points);
                if close_open_path
                    && pts.len() >= 3
                    && let Some(&first) = pts.first()
                {
                    pts.push(first);
                }
                pts
            }
            _ => {
                let mut ring = self.closed_ring();
                if let Some(&first) = ring.first() {
                    ring.push(first);
                }
                ring
            }
        }
    }

    /// Closed non-repeating polygon ring suitable for [`crate::selection::Mask::polygon_patch`].
    /// Returns `None` for `Line` or paths with fewer than 3 vertices.
    pub fn fill_polygon(&self) -> Option<Vec<Vec2>> {
        match self.kind {
            GeometricShapeKind::Line => None,
            GeometricShapeKind::Polyline => (self.points.len() >= 3).then(|| self.points.clone()),
            GeometricShapeKind::Bezier => {
                let pts = sample_bezier(&self.points);
                (pts.len() >= 3).then_some(pts)
            }
            _ => {
                let ring = self.closed_ring();
                (ring.len() >= 3).then_some(ring)
            }
        }
    }

    /// Editable control handles in canvas coordinates.
    pub fn handles(&self) -> Vec<Vec2> {
        self.points.clone()
    }

    /// Moves handle `index` to `to` (canvas coordinates), keeping Bézier handles smoothly linked
    /// unless `free_bezier` is true.
    pub fn move_handle(&mut self, index: usize, to: Vec2, free_bezier: bool) {
        if !to.is_finite() {
            return;
        }
        if self.kind == GeometricShapeKind::Bezier {
            let Some(&old) = self.points.get(index) else { return };
            if let Some(slot) = self.points.get_mut(index) {
                *slot = to;
            }
            if index.is_multiple_of(3) {
                // Anchor moved: carry its adjacent control handles with it.
                let delta = to - old;
                if let Some(prev) = index.checked_sub(1).and_then(|i| self.points.get_mut(i)) {
                    *prev = *prev + delta;
                }
                if let Some(next) = self.points.get_mut(index + 1) {
                    *next = *next + delta;
                }
            } else if !free_bezier {
                // Control handle moved: mirror the opposite control across its anchor.
                let (anchor_idx, pair_idx) =
                    if index % 3 == 1 { (index - 1, index.checked_sub(2)) } else { (index + 1, Some(index + 2)) };
                if let Some(&anchor) = self.points.get(anchor_idx)
                    && let Some(other) = pair_idx.and_then(|p| self.points.get_mut(p))
                {
                    *other = anchor * 2.0 - to;
                }
            }
            return;
        }
        if !self.kind.is_multi_point()
            && index == 1
            && (self.params.constrain_aspect || self.params.snap_angle)
            && let Some(&start) = self.points.first()
        {
            let snapped =
                constrain_drag_end(self.kind, start, to, self.params.constrain_aspect, self.params.snap_angle);
            if let Some(slot) = self.points.get_mut(1) {
                *slot = snapped;
            }
            return;
        }
        if let Some(slot) = self.points.get_mut(index) {
            *slot = to;
        }
    }

    /// Axis-aligned bounding box `[min, max]` of the shape outline, or `None` if empty.
    pub fn bounds(&self) -> Option<[Vec2; 2]> {
        let pts = self.outline(false);
        let first = *pts.first()?;
        let (mut lo, mut hi) = (first, first);
        for p in pts.into_iter().skip(1) {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        Some([lo, hi])
    }

    fn closed_ring(&self) -> Vec<Vec2> {
        let (Some(&a), Some(&b)) = (self.points.first(), self.points.get(1)) else {
            return Vec::new();
        };
        let rot = if self.params.snap_angle {
            (self.params.rotation / ANGLE_STEP).round() * ANGLE_STEP
        } else {
            self.params.rotation
        };
        let center = a.lerp(b, 0.5);
        let rx = (b.x - a.x).abs() * 0.5;
        let ry = (b.y - a.y).abs() * 0.5;
        if rx < 0.5 && ry < 0.5 {
            return Vec::new();
        }
        let (sin_r, cos_r) = rot.sin_cos();
        let rotate = |p: Vec2| -> Vec2 {
            if rot.abs() < 1e-6 {
                p
            } else {
                let d = p - center;
                center + Vec2::new(d.x * cos_r - d.y * sin_r, d.x * sin_r + d.y * cos_r)
            }
        };
        match self.kind {
            GeometricShapeKind::Ellipse => (0..CURVE_STEPS)
                .map(|i| {
                    let t = TAU * i as f32 / CURVE_STEPS as f32;
                    rotate(Vec2::new(center.x + rx * t.cos(), center.y + ry * t.sin()))
                })
                .collect(),
            GeometricShapeKind::Rectangle => {
                let x0 = a.x.min(b.x);
                let y0 = a.y.min(b.y);
                let x1 = a.x.max(b.x);
                let y1 = a.y.max(b.y);
                let cr = self.params.corner_radius.clamp(0.0, 1.0) * rx.min(ry);
                if cr < 0.5 {
                    vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
                        .into_iter()
                        .map(rotate)
                        .collect()
                } else {
                    let corners = [
                        (Vec2::new(x1 - cr, y0 + cr), -FRAC_PI_2, 0.0),
                        (Vec2::new(x1 - cr, y1 - cr), 0.0, FRAC_PI_2),
                        (Vec2::new(x0 + cr, y1 - cr), FRAC_PI_2, PI),
                        (Vec2::new(x0 + cr, y0 + cr), PI, PI + FRAC_PI_2),
                    ];
                    let mut out = Vec::with_capacity(corners.len() * (CORNER_STEPS + 1));
                    for (cc, start_a, end_a) in corners {
                        for k in 0..=CORNER_STEPS {
                            let t = start_a + (end_a - start_a) * (k as f32 / CORNER_STEPS as f32);
                            out.push(rotate(Vec2::new(cc.x + cr * t.cos(), cc.y + cr * t.sin())));
                        }
                    }
                    out
                }
            }
            GeometricShapeKind::Triangle => {
                let x0 = a.x.min(b.x);
                let y0 = a.y.min(b.y);
                let x1 = a.x.max(b.x);
                let y1 = a.y.max(b.y);
                let apex_up = b.y >= a.y;
                let pts = if apex_up {
                    vec![Vec2::new((x0 + x1) * 0.5, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
                } else {
                    vec![Vec2::new((x0 + x1) * 0.5, y1), Vec2::new(x0, y0), Vec2::new(x1, y0)]
                };
                pts.into_iter().map(rotate).collect()
            }
            GeometricShapeKind::Polygon => {
                let n = self.params.sides.clamp(3, 24) as usize;
                (0..n)
                    .map(|i| {
                        let t = -FRAC_PI_2 + TAU * i as f32 / n as f32;
                        rotate(Vec2::new(center.x + rx * t.cos(), center.y + ry * t.sin()))
                    })
                    .collect()
            }
            GeometricShapeKind::Star => {
                let n = self.params.star_points.clamp(3, 24) as usize;
                let inner = self.params.star_inner_ratio.clamp(0.1, 0.9);
                (0..n * 2)
                    .map(|i| {
                        let t = -FRAC_PI_2 + PI * i as f32 / n as f32;
                        let k = if i % 2 == 0 { 1.0 } else { inner };
                        rotate(Vec2::new(center.x + rx * k * t.cos(), center.y + ry * k * t.sin()))
                    })
                    .collect()
            }
            GeometricShapeKind::Arrow => arrow_ring(a, b, self.params.arrow_head_ratio, self.params.arrow_shaft_ratio),
            GeometricShapeKind::Line | GeometricShapeKind::Polyline | GeometricShapeKind::Bezier => Vec::new(),
        }
    }
}

fn sanitize(p: Vec2) -> Vec2 {
    Vec2::new(if p.x.is_finite() { p.x } else { 0.0 }, if p.y.is_finite() { p.y } else { 0.0 })
}

fn snap_direction(start: Vec2, end: Vec2) -> Vec2 {
    let delta = end - start;
    let len = delta.length();
    if len < 1e-4 {
        return end;
    }
    let angle = (delta.y.atan2(delta.x) / ANGLE_STEP).round() * ANGLE_STEP;
    start + Vec2::new(angle.cos(), angle.sin()) * len
}

fn constrain_drag_end(kind: GeometricShapeKind, start: Vec2, end: Vec2, aspect: bool, snap_angle: bool) -> Vec2 {
    if matches!(kind, GeometricShapeKind::Line | GeometricShapeKind::Arrow) {
        return if aspect || snap_angle { snap_direction(start, end) } else { end };
    }
    if aspect {
        let d = end - start;
        let side = d.x.abs().max(d.y.abs());
        let sx = if d.x < 0.0 { -1.0 } else { 1.0 };
        let sy = if d.y < 0.0 { -1.0 } else { 1.0 };
        return Vec2::new(start.x + sx * side, start.y + sy * side);
    }
    end
}

fn arrow_ring(start: Vec2, end: Vec2, head_ratio: f32, shaft_ratio: f32) -> Vec<Vec2> {
    let d = end - start;
    let len = d.length();
    if len < 1.0 {
        return Vec::new();
    }
    let dir = d * (1.0 / len);
    let perp = Vec2::new(-dir.y, dir.x);
    let head_len = (len * head_ratio.clamp(0.15, 0.65)).min(len * 0.85);
    let head_half = (head_len * 0.65).max(4.0);
    let shaft_half = (head_half * shaft_ratio.clamp(0.15, 0.8)).max(1.5);
    let neck = end - dir * head_len;
    vec![
        start + perp * shaft_half,
        neck + perp * shaft_half,
        neck + perp * head_half,
        end,
        neck - perp * head_half,
        neck - perp * shaft_half,
        start - perp * shaft_half,
    ]
}

fn sample_bezier(nodes: &[Vec2]) -> Vec<Vec2> {
    let spans = nodes.len().saturating_sub(1) / 3;
    if spans == 0 {
        return nodes.to_vec();
    }
    let Some(&start) = nodes.first() else { return Vec::new() };
    let mut out = Vec::with_capacity(spans * BEZIER_SPAN_STEPS + 1);
    out.push(start);
    for span in 0..spans {
        let base = span * 3;
        let (Some(&p0), Some(&p1), Some(&p2), Some(&p3)) =
            (nodes.get(base), nodes.get(base + 1), nodes.get(base + 2), nodes.get(base + 3))
        else {
            break;
        };
        for k in 1..=BEZIER_SPAN_STEPS {
            let t = k as f32 / BEZIER_SPAN_STEPS as f32;
            let u = 1.0 - t;
            let pt = p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t);
            out.push(pt);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_drag_shapes_produce_finite_geometry_and_constrained_aspect() {
        let start = Vec2::new(20.0, 30.0);
        let end = Vec2::new(140.0, 90.0);
        for kind in [
            GeometricShapeKind::Line,
            GeometricShapeKind::Ellipse,
            GeometricShapeKind::Rectangle,
            GeometricShapeKind::Triangle,
            GeometricShapeKind::Polygon,
            GeometricShapeKind::Star,
            GeometricShapeKind::Arrow,
        ] {
            let params = ShapeParams { corner_radius: 0.3, sides: 7, star_points: 5, ..ShapeParams::default() };
            let shape = GeometricShape::from_drag(kind, start, end, params);
            assert!(shape.is_valid(), "{kind:?} should be valid");
            let outline = shape.outline(false);
            assert!(outline.len() >= 2, "{kind:?} outline");
            assert!(outline.iter().all(|p| p.is_finite()), "{kind:?} finite");
            if kind == GeometricShapeKind::Line {
                assert!(shape.fill_polygon().is_none());
            } else {
                let poly = shape.fill_polygon().expect("closed fill polygon");
                assert!(poly.len() >= 3);
                assert_eq!(outline.first(), outline.last(), "{kind:?} closes cleanly");
            }
        }

        // Constrain aspect produces square bounding box for Rectangle/Ellipse and 15° snap for Line.
        let sq = GeometricShape::from_drag(
            GeometricShapeKind::Rectangle,
            Vec2::new(10.0, 10.0),
            Vec2::new(110.0, 40.0),
            ShapeParams { constrain_aspect: true, ..ShapeParams::default() },
        );
        let [lo, hi] = sq.bounds().expect("bounds");
        assert!(((hi.x - lo.x) - (hi.y - lo.y)).abs() < 1e-3);

        let snapped = GeometricShape::from_drag(
            GeometricShapeKind::Line,
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 10.0),
            ShapeParams { snap_angle: true, ..ShapeParams::default() },
        );
        let d = snapped.points[1] - snapped.points[0];
        let angle = d.y.atan2(d.x);
        assert!((angle - 0.0).abs() < 1e-3, "snaps 5.7° to 0°, got {angle}");
    }

    #[test]
    fn bezier_handles_move_smoothly_and_anchor_carries_controls() {
        let mut shape = GeometricShape::bezier_from_anchors(
            &[Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(200.0, 100.0)],
            ShapeParams::default(),
        );
        assert_eq!(shape.handles().len(), 7);
        let c_in_before = shape.points[2];
        let c_out_before = shape.points[4];
        // Move middle anchor (index 3) by (+10, -20): both controls shift by (+10, -20).
        shape.move_handle(3, Vec2::new(110.0, -20.0), false);
        assert!((shape.points[2] - (c_in_before + Vec2::new(10.0, -20.0))).length() < 1e-4);
        assert!((shape.points[4] - (c_out_before + Vec2::new(10.0, -20.0))).length() < 1e-4);

        // Move control 4: control 2 mirrors across anchor 3.
        let new_c4 = Vec2::new(150.0, -10.0);
        shape.move_handle(4, new_c4, false);
        let expected_c2 = shape.points[3] * 2.0 - new_c4;
        assert!((shape.points[2] - expected_c2).length() < 1e-4);
        assert!(shape.outline(false).len() > 20);
    }

    #[test]
    fn polygon_sides_star_ratio_and_rounded_rect_respect_params() {
        let hex = GeometricShape::from_drag(
            GeometricShapeKind::Polygon,
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 100.0),
            ShapeParams { sides: 6, ..ShapeParams::default() },
        );
        assert_eq!(hex.fill_polygon().expect("hex").len(), 6);

        let star = GeometricShape::from_drag(
            GeometricShapeKind::Star,
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 100.0),
            ShapeParams { star_points: 5, star_inner_ratio: 0.4, ..ShapeParams::default() },
        );
        assert_eq!(star.fill_polygon().expect("star").len(), 10);

        let sharp = GeometricShape::from_drag(
            GeometricShapeKind::Rectangle,
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 100.0),
            ShapeParams { corner_radius: 0.0, ..ShapeParams::default() },
        );
        let rounded = GeometricShape::from_drag(
            GeometricShapeKind::Rectangle,
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 100.0),
            ShapeParams { corner_radius: 0.5, ..ShapeParams::default() },
        );
        assert_eq!(sharp.fill_polygon().expect("sharp").len(), 4);
        assert!(rounded.fill_polygon().expect("rounded").len() > 20);
    }
}
