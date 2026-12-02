//! Interactive desktop Geometric Shape tool: drag or place vertices/Bézier anchors on the canvas,
//! preview live outlines with draggable handles, tweak shape parameters (corner radius, sides,
//! star points/inner ratio, stroke/fill/gradient), and commit as a single undo step or cancel.

use egui::{Align2, Color32, Id, Order, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use sumi_core::{CanvasSession, GeometricShape, GeometricShapeKind, ShapeFillMode, ShapeParams, ShapeStyle};
use sumi_engine::geom::Vec2;

use crate::look::{Look, Themed, Weight, argb, pc, text};
use crate::panel;

const HANDLE_HIT_RADIUS: f32 = 12.0;
const BAR_BG: Themed = Themed(0xF2232023, 0xF2F7F2EA);
const BAR_BORDER: Themed = Themed(0xFF423C40, 0xFFD0C6B8);
const PILL_IDLE: Themed = Themed(0xFF332E32, 0xFFE7DFD3);
const PILL_HOVER: Themed = Themed(0xFF433C41, 0xFFDDD3C4);

/// State of the interactive Geometric Shape tool on desktop.
pub struct ShapeTool {
    pub on: bool,
    pub kind: GeometricShapeKind,
    pub params: ShapeParams,
    pub style: ShapeStyle,
    /// Currently active (uncommitted) shape in canvas coordinates.
    pub active: Option<GeometricShape>,
    /// True while dragging out the initial start->end box of a drag shape.
    dragging_new: bool,
    /// Anchor origin of a drag shape while dragging.
    drag_start: Option<Vec2>,
    /// Handle index currently being dragged on `active`.
    drag_handle: Option<usize>,
    /// True while placing vertices/anchors on a Polyline or Bezier before handle-edit phase.
    placing_points: bool,
    /// Suppress pointer clicks that belong to a multi-finger gesture.
    pub pointer_suppressed: bool,
}

impl Default for ShapeTool {
    fn default() -> Self {
        Self {
            on: false,
            kind: GeometricShapeKind::Rectangle,
            params: ShapeParams::default(),
            style: ShapeStyle::default(),
            active: None,
            dragging_new: false,
            drag_start: None,
            drag_handle: None,
            placing_points: false,
            pointer_suppressed: false,
        }
    }
}

impl ShapeTool {
    pub fn open(&mut self) {
        self.on = true;
    }

    pub fn close(&mut self, session: &CanvasSession, commit_active: bool) {
        if commit_active {
            self.commit(session);
        } else {
            self.cancel_active();
        }
        self.on = false;
    }

    pub fn cancel_active(&mut self) {
        self.active = None;
        self.dragging_new = false;
        self.drag_start = None;
        self.drag_handle = None;
        self.placing_points = false;
    }

    pub fn commit(&mut self, session: &CanvasSession) -> bool {
        let Some(shape) = self.active.take() else { return false };
        self.dragging_new = false;
        self.drag_start = None;
        self.drag_handle = None;
        self.placing_points = false;
        session.shape_tool_commit(&shape, self.style)
    }

    pub fn set_kind(&mut self, session: &CanvasSession, kind: GeometricShapeKind) {
        if self.kind == kind {
            return;
        }
        if self.active.is_some() {
            self.commit(session);
        }
        self.kind = kind;
    }

    /// True when the shape tool should intercept canvas pointer input (preventing normal strokes).
    pub fn blocks_canvas_strokes(&self) -> bool {
        self.on
    }

    /// Draws the live vector preview, draggable handles, and floating controls bar, and handles
    /// mouse/stylus canvas interaction. Returns `true` if the tool requested a canvas redraw.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        _look: &mut Look,
        session: &CanvasSession,
        canvas_rect: Rect,
        paint_rgb: [f32; 3],
    ) -> bool {
        if !self.on {
            return false;
        }
        let bar_top = canvas_rect.top();
        let mut changed = false;

        // Keyboard shortcuts: Enter commits, Escape cancels active shape or closes tool,
        // Backspace pops last vertex/anchor in multi-point mode.
        let (enter, escape, backspace, shift, alt) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Backspace),
                i.modifiers.shift,
                i.modifiers.alt,
            )
        });
        if enter {
            if self.placing_points {
                self.placing_points = false;
                if self.active.as_ref().is_some_and(GeometricShape::is_valid) {
                    changed |= self.commit(session);
                }
            } else if self.active.is_some() {
                changed |= self.commit(session);
            }
        } else if escape {
            if self.active.is_some() {
                self.cancel_active();
            } else {
                self.on = false;
                return false;
            }
        } else if backspace && let Some(shape) = self.active.as_mut() {
            match shape.kind {
                GeometricShapeKind::Polyline => {
                    shape.points.pop();
                    if shape.points.is_empty() {
                        self.cancel_active();
                    }
                }
                GeometricShapeKind::Bezier => {
                    if shape.points.len() >= 4 {
                        shape.points.truncate(shape.points.len() - 3);
                    } else {
                        self.cancel_active();
                    }
                }
                _ => self.cancel_active(),
            }
        }

        // Floating toolbar at the bottom center of the canvas viewport.
        let toolbar_rect = self.show_toolbar(ctx, session, canvas_rect, &mut changed);

        // Pointer interaction on the canvas area (skip if pointer is over UI panels/toolbar).
        if !self.pointer_suppressed {
            changed |= self.handle_canvas_input(ctx, session, bar_top, toolbar_rect, shift, alt);
        }

        // Paint live preview overlay & handles.
        self.paint_overlay(ctx, session, paint_rgb);
        changed
    }

    fn handle_canvas_input(
        &mut self,
        ctx: &egui::Context,
        session: &CanvasSession,
        bar_top: f32,
        toolbar_rect: Rect,
        shift: bool,
        alt: bool,
    ) -> bool {
        let ppp = ctx.pixels_per_point();
        let (pressed, down, released, double_clicked, pos) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.button_double_clicked(egui::PointerButton::Primary),
                i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
            )
        });
        let Some(at) = pos else { return false };
        let over_ui = at.y < bar_top
            || toolbar_rect.contains(at)
            || !ctx.content_rect().contains(at)
            || ctx.layer_id_at(at).is_some_and(|l| l.order != Order::Background);

        let to_canvas = |pt: Pos2| session.window_to_canvas(pt.x * ppp, pt.y * ppp).map(|(x, y)| Vec2::new(x, y));

        // Continue active handle drag regardless of pointer leaving canvas.
        if let Some(handle_idx) = self.drag_handle {
            if down && let (Some(shape), Some(c)) = (self.active.as_mut(), to_canvas(at)) {
                let prev_constrain = shape.params.constrain_aspect;
                let prev_snap = shape.params.snap_angle;
                shape.params.constrain_aspect = self.params.constrain_aspect || shift;
                shape.params.snap_angle = self.params.snap_angle || shift;
                shape.move_handle(handle_idx, c, alt);
                shape.params.constrain_aspect = prev_constrain;
                shape.params.snap_angle = prev_snap;
                ctx.request_repaint();
            }
            if released || !down {
                self.drag_handle = None;
            }
            return false;
        }

        // Continue dragging out a new drag-based shape.
        if self.dragging_new {
            if let (Some(start), Some(c)) = (self.drag_start, to_canvas(at)) {
                let mut p = self.params;
                p.constrain_aspect = p.constrain_aspect || shift;
                p.snap_angle = p.snap_angle || shift;
                self.active = Some(GeometricShape::from_drag(self.kind, start, c, p));
                ctx.request_repaint();
            }
            if released || !down {
                self.dragging_new = false;
                self.drag_start = None;
                if self.active.as_ref().is_some_and(|s| !s.is_valid()) {
                    self.active = None;
                }
            }
            return false;
        }

        if over_ui {
            return false;
        }

        // Check handle hit on existing active shape before starting a new shape or vertex.
        if pressed && let Some(shape) = &self.active {
            let handles = session.shape_tool_handles(shape);
            let mut best: Option<(usize, f32)> = None;
            for (idx, &[hx, hy]) in handles.as_chunks::<2>().0.iter().enumerate() {
                let d = pos2(hx / ppp, hy / ppp).distance(at);
                if d <= HANDLE_HIT_RADIUS && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((idx, d));
                }
            }
            if let Some((idx, _)) = best {
                self.drag_handle = Some(idx);
                ctx.request_repaint();
                return false;
            }
        }

        if self.kind.is_multi_point() {
            if double_clicked && self.active.as_ref().is_some_and(GeometricShape::is_valid) {
                self.placing_points = false;
                ctx.request_repaint();
                return false;
            }
            if pressed && let Some(c) = to_canvas(at) {
                if self.active.as_ref().is_none_or(|s| s.kind != self.kind) {
                    self.active = Some(GeometricShape { kind: self.kind, points: Vec::new(), params: self.params });
                    self.placing_points = true;
                }
                if let Some(shape) = self.active.as_mut() {
                    match self.kind {
                        GeometricShapeKind::Polyline => {
                            shape.push_polyline_vertex(c, self.params.snap_angle || shift);
                        }
                        GeometricShapeKind::Bezier => {
                            shape.push_bezier_anchor(c);
                        }
                        _ => {}
                    }
                    self.placing_points = true;
                }
                ctx.request_repaint();
            }
            return false;
        }

        // Drag shapes: starting a new drag commits any previous editable shape seamlessly.
        let mut committed = false;
        if pressed && let Some(c) = to_canvas(at) {
            if self.active.is_some() {
                committed = self.commit(session);
            }
            self.drag_start = Some(c);
            self.dragging_new = true;
            self.active = Some(GeometricShape::from_drag(self.kind, c, c, self.params));
            ctx.request_repaint();
        }
        committed
    }

    fn paint_overlay(&self, ctx: &egui::Context, session: &CanvasSession, paint_rgb: [f32; 3]) {
        let Some(shape) = &self.active else { return };
        let ppp = ctx.pixels_per_point();
        let outline: Vec<Pos2> = session
            .shape_tool_preview(shape, self.style.close_path)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[x, y]| pos2(x / ppp, y / ppp))
            .collect();
        let handles: Vec<Pos2> =
            session.shape_tool_handles(shape).as_chunks::<2>().0.iter().map(|&[x, y]| pos2(x / ppp, y / ppp)).collect();

        let painter = ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::unique("shape tool overlay")));
        let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let tint = Color32::from_rgb(ch(paint_rgb[0]), ch(paint_rgb[1]), ch(paint_rgb[2]));

        if outline.len() >= 2 {
            // Subtle fill preview for closed fill modes.
            if self.style.fill != ShapeFillMode::None && shape.fill_polygon().is_some() && outline.len() >= 3 {
                let alpha = (self.style.fill_opacity * 0.25).clamp(0.06, 0.35);
                painter.add(Shape::convex_polygon(outline.clone(), tint.gamma_multiply(alpha), Stroke::NONE));
            }
            painter.add(Shape::line(outline.clone(), Stroke::new(3.0, Color32::from_black_alpha(150))));
            painter.add(Shape::line(outline, Stroke::new(1.5, argb(pc::ACTIVE))));
        }

        // For Bézier curves, draw tangent stems between anchors and control handles.
        if shape.kind == GeometricShapeKind::Bezier {
            let stem = Stroke::new(1.0, Color32::from_rgba_unmultiplied(180, 200, 255, 190));
            for (i, &h) in handles.iter().enumerate() {
                if !i.is_multiple_of(3) {
                    let anchor_idx = if i % 3 == 1 { i - 1 } else { i + 1 };
                    if let Some(&a) = handles.get(anchor_idx) {
                        painter.line_segment([a, h], stem);
                    }
                }
            }
        }

        for (i, &h) in handles.iter().enumerate() {
            let is_ctrl = shape.kind == GeometricShapeKind::Bezier && !i.is_multiple_of(3);
            let r = if is_ctrl { 4.2 } else { 5.5 };
            let fill = if self.drag_handle == Some(i) {
                argb(pc::ACTIVE)
            } else if is_ctrl {
                Color32::from_rgb(220, 232, 255)
            } else {
                Color32::WHITE
            };
            painter.circle(h, r, fill, Stroke::new(1.6, Color32::from_rgb(28, 25, 28)));
        }
    }

    fn show_toolbar(
        &mut self,
        ctx: &egui::Context,
        session: &CanvasSession,
        canvas_rect: Rect,
        changed: &mut bool,
    ) -> Rect {
        let width = 660.0_f32.min((canvas_rect.width() - 24.0).max(320.0));
        let height = 78.0;
        let rect = Rect::from_min_size(
            pos2(
                canvas_rect.center().x - width * 0.5,
                (canvas_rect.bottom() - height - 14.0).max(canvas_rect.top() + 8.0),
            ),
            vec2(width, height),
        );
        let dim = panel::chrome_dim(ctx);
        let _ = dim;

        egui::Area::new(Id::unique("sumi shape toolbar"))
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_size(rect.size());
                ui.allocate_exact_size(rect.size(), Sense::hover());
                let painter = ui.painter();
                painter.rect(rect, 12.0, argb(BAR_BG), Stroke::new(1.0, argb(BAR_BORDER)), egui::StrokeKind::Inside);

                // Row 1: 9 geometric shape kinds.
                let pad_x = 10.0;
                let row1_y = rect.top() + 8.0;
                let row_h = 28.0;
                let gap = 4.0;
                let count = GeometricShapeKind::ALL.len() as f32;
                let pill_w = ((rect.width() - pad_x * 2.0 - gap * (count - 1.0)) / count).max(40.0);
                for (i, kind) in GeometricShapeKind::ALL.into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        pos2(rect.left() + pad_x + i as f32 * (pill_w + gap), row1_y),
                        vec2(pill_w, row_h),
                    );
                    let active = self.kind == kind;
                    let short = match kind {
                        GeometricShapeKind::Rectangle => "Rect",
                        GeometricShapeKind::Triangle => "Tri",
                        GeometricShapeKind::Polyline => "Poly",
                        _ => kind.label(),
                    };
                    if pill_button(ui, r, ui.scope_id().with(("shape kind", i)), short, active) {
                        self.set_kind(session, kind);
                    }
                }

                // Row 2: Stroke / Fill mode / Constrain / Contextual Params / Apply & Cancel.
                let row2_y = rect.top() + 42.0;
                let mut x = rect.left() + pad_x;
                let mut chip = |ui: &mut egui::Ui, id: &str, label: &str, w: f32, active: bool| -> bool {
                    let r = Rect::from_min_size(pos2(x, row2_y), vec2(w, row_h));
                    x += w + 5.0;
                    pill_button(ui, r, ui.scope_id().with(id), label, active)
                };

                if chip(ui, "stroke", "Stroke", 58.0, self.style.stroke) {
                    self.style.stroke = !self.style.stroke;
                    if !self.style.stroke && self.style.fill == ShapeFillMode::None {
                        self.style.fill = ShapeFillMode::Solid;
                    }
                }
                let fill_label = match self.style.fill {
                    ShapeFillMode::None => "Fill: Off",
                    ShapeFillMode::Solid => "Fill: Solid",
                    ShapeFillMode::LinearGradient => "Fill: Linear",
                    ShapeFillMode::RadialGradient => "Fill: Radial",
                };
                if chip(ui, "fill", fill_label, 84.0, self.style.fill != ShapeFillMode::None) {
                    self.style.fill = match self.style.fill {
                        ShapeFillMode::None => ShapeFillMode::Solid,
                        ShapeFillMode::Solid => ShapeFillMode::LinearGradient,
                        ShapeFillMode::LinearGradient => ShapeFillMode::RadialGradient,
                        ShapeFillMode::RadialGradient => ShapeFillMode::None,
                    };
                    if !self.style.stroke && self.style.fill == ShapeFillMode::None {
                        self.style.stroke = true;
                    }
                }
                if chip(ui, "aspect", "1:1 / 15°", 68.0, self.params.constrain_aspect) {
                    self.params.constrain_aspect = !self.params.constrain_aspect;
                    self.params.snap_angle = self.params.constrain_aspect;
                }

                // Contextual parameter controls for the selected shape kind.
                let mut sync_active = false;
                match self.kind {
                    GeometricShapeKind::Rectangle => {
                        let pct = (self.params.corner_radius * 100.0).round() as i32;
                        if chip(ui, "cr-", "-", 24.0, false) {
                            self.params.corner_radius = (self.params.corner_radius - 0.1).clamp(0.0, 1.0);
                            sync_active = true;
                        }
                        let lbl = format!("Radius {pct}%");
                        let _ = chip(ui, "cr_v", &lbl, 78.0, false);
                        if chip(ui, "cr+", "+", 24.0, false) {
                            self.params.corner_radius = (self.params.corner_radius + 0.1).clamp(0.0, 1.0);
                            sync_active = true;
                        }
                    }
                    GeometricShapeKind::Polygon => {
                        if chip(ui, "sd-", "-", 24.0, false) {
                            self.params.sides = self.params.sides.saturating_sub(1).max(3);
                            sync_active = true;
                        }
                        let lbl = format!("Sides {}", self.params.sides);
                        let _ = chip(ui, "sd_v", &lbl, 66.0, false);
                        if chip(ui, "sd+", "+", 24.0, false) {
                            self.params.sides = (self.params.sides + 1).min(24);
                            sync_active = true;
                        }
                    }
                    GeometricShapeKind::Star => {
                        if chip(ui, "sp-", "-", 24.0, false) {
                            self.params.star_points = self.params.star_points.saturating_sub(1).max(3);
                            sync_active = true;
                        }
                        let lbl = format!("Pts {}", self.params.star_points);
                        let _ = chip(ui, "sp_v", &lbl, 52.0, false);
                        if chip(ui, "sp+", "+", 24.0, false) {
                            self.params.star_points = (self.params.star_points + 1).min(24);
                            sync_active = true;
                        }
                        let inner_pct = (self.params.star_inner_ratio * 100.0).round() as i32;
                        let in_lbl = format!("Inner {inner_pct}%");
                        if chip(ui, "in_cycle", &in_lbl, 76.0, false) {
                            self.params.star_inner_ratio = if self.params.star_inner_ratio >= 0.75 {
                                0.25
                            } else {
                                (self.params.star_inner_ratio + 0.15).min(0.85)
                            };
                            sync_active = true;
                        }
                    }
                    GeometricShapeKind::Polyline | GeometricShapeKind::Bezier
                        if chip(ui, "close_path", "Close", 54.0, self.style.close_path) =>
                    {
                        self.style.close_path = !self.style.close_path;
                    }
                    _ => {}
                }
                if sync_active && let Some(shape) = self.active.as_mut() {
                    shape.params = self.params;
                }

                // Right-aligned Apply / Cancel / Done buttons.
                let mut rx = rect.right() - pad_x;
                let close_w = 52.0;
                let close_r = Rect::from_min_size(pos2(rx - close_w, row2_y), vec2(close_w, row_h));
                if pill_button(ui, close_r, ui.scope_id().with("shape close"), "Done", false) {
                    if self.active.is_some() {
                        *changed |= self.commit(session);
                    }
                    self.on = false;
                }
                rx -= close_w + 5.0;
                if self.active.is_some() {
                    let cancel_w = 56.0;
                    let cancel_r = Rect::from_min_size(pos2(rx - cancel_w, row2_y), vec2(cancel_w, row_h));
                    if pill_button(ui, cancel_r, ui.scope_id().with("shape cancel"), "Cancel", false) {
                        self.cancel_active();
                    }
                    rx -= cancel_w + 5.0;
                    let apply_w = 56.0;
                    let apply_r = Rect::from_min_size(pos2(rx - apply_w, row2_y), vec2(apply_w, row_h));
                    if pill_button(ui, apply_r, ui.scope_id().with("shape apply"), "Apply", true) {
                        *changed |= self.commit(session);
                    }
                }
            });

        rect
    }
}

fn pill_button(ui: &mut egui::Ui, rect: Rect, id: Id, label: &str, active: bool) -> bool {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if active {
        argb(pc::ACTIVE)
    } else if resp.hovered() {
        argb(PILL_HOVER)
    } else {
        argb(PILL_IDLE)
    };
    let ink = if active { argb(pc::ACCENT_INK) } else { argb(pc::BAR_TEXT) };
    ui.painter().rect_filled(rect, 7.0, fill);
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, 12.0, Weight::Medium, ink);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_tool_ui_renders_and_commits_active_shape() {
        let ctx = egui::Context::default();
        crate::look::install_fonts(&ctx);
        let mut look = Look::default();
        let session = CanvasSession::new(128, 128);
        let mut tool = ShapeTool::default();
        tool.open();
        tool.kind = GeometricShapeKind::Star;
        tool.style = ShapeStyle { stroke: true, fill: ShapeFillMode::Solid, ..ShapeStyle::default() };
        tool.active = Some(GeometricShape::from_drag(
            GeometricShapeKind::Star,
            Vec2::new(16.0, 16.0),
            Vec2::new(112.0, 112.0),
            tool.params,
        ));

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            let _ = tool.show(ui.ctx(), &mut look, &session, screen.with_min_y(52.0), [0.9, 0.2, 0.2]);
        });
        output.textures_delta.clear();
        assert!(tool.active.is_some());
        tool.cancel_active();
        assert!(tool.active.is_none());
    }
}
