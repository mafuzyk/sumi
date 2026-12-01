//! Floating Comic & Manga studio panel exposing undoable speech balloons, panel grids, and
//! monochrome/tinted screentones on the current paint layer.

use egui::{Align2, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use sumi_core::{CanvasSession, ComicBalloonShape, ComicBalloonSpec, ComicFrameSpec, ComicScreentoneSpec};

use crate::look::{Look, Themed, Weight, argb, pc, text};
use crate::panel;

const PANEL_WIDTH: f32 = 296.0;
const PANEL_HEIGHT: f32 = 356.0;
const PANEL_PAD: f32 = 14.0;
const HEADER_HEIGHT: f32 = 34.0;
const TAB_HEIGHT: f32 = 26.0;

const TEXT: Themed = pc::TEXT;
const MUTED: Themed = Themed(0xFF9C9699, 0xFF6B6560);
const TRACK: Themed = Themed(0xFF3A3639, 0xFFE5DED4);
const CHIP_OFF: Themed = Themed(0xFF332F32, 0xFFEDE6DC);
const CHIP_EDGE: Themed = Themed(0xFF4A4448, 0xFFD4CBBF);
const ACCENT: Themed = pc::ACTIVE;
const ON_ACCENT: Themed = pc::ACCENT_INK;
const DIVIDER: Themed = Themed(0xFF3D383B, 0xFFDDD5CA);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComicTab {
    Balloon,
    Panels,
    Tone,
}

/// Floating studio panel for manga speech balloons, divided panel frames, and screentones.
pub struct ComicPanel {
    pub open: bool,
    tab: ComicTab,
    pos: Option<Pos2>,
    // Balloon parameters
    shape: ComicBalloonShape,
    width_pct: f32,
    height_pct: f32,
    center_x_pct: f32,
    center_y_pct: f32,
    tail: bool,
    tail_x_pct: f32,
    tail_y_pct: f32,
    stroke_width: f32,
    fill_white: bool,
    // Panel grid parameters
    rows: u32,
    cols: u32,
    gutter: f32,
    thickness: f32,
    margin_pct: f32,
    // Screentone parameters
    angle_deg: f32,
    spacing: f32,
    dot_ratio: f32,
    tone: u8,
    use_ink_color: bool,
}

impl Default for ComicPanel {
    fn default() -> Self {
        Self {
            open: false,
            tab: ComicTab::Balloon,
            pos: None,
            shape: ComicBalloonShape::Rounded,
            width_pct: 45.0,
            height_pct: 28.0,
            center_x_pct: 50.0,
            center_y_pct: 32.0,
            tail: true,
            tail_x_pct: 42.0,
            tail_y_pct: 58.0,
            stroke_width: 4.0,
            fill_white: true,
            rows: 2,
            cols: 2,
            gutter: 24.0,
            thickness: 6.0,
            margin_pct: 6.0,
            angle_deg: 45.0,
            spacing: 10.0,
            dot_ratio: 0.35,
            tone: 180,
            use_ink_color: false,
        }
    }
}

fn ink_to_rgba([r, g, b]: [f32; 3]) -> [u8; 4] {
    let ch = |v: f32| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
    [ch(r), ch(g), ch(b), 255]
}

fn pill_button(ui: &mut Ui, label: &str, active: bool, width: f32, height: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if active {
        argb(ACCENT)
    } else if resp.hovered() {
        argb(TRACK)
    } else {
        argb(CHIP_OFF)
    };
    let fg = if active { argb(ON_ACCENT) } else { argb(TEXT) };
    let radius = CornerRadius::same((height * 0.5).round() as u8);
    ui.painter().rect(rect, radius, fill, Stroke::new(1.0, argb(CHIP_EDGE)), egui::StrokeKind::Inside);
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, 12.0, Weight::Medium, fg);
    resp.clicked()
}

fn action_button(ui: &mut Ui, label: &str, enabled: bool, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width.max(40.0), 32.0), Sense::click());
    let fill = if !enabled {
        argb(CHIP_OFF)
    } else if resp.hovered() || resp.is_pointer_button_down_on() {
        argb(ACCENT).linear_multiply(1.1)
    } else {
        argb(ACCENT)
    };
    let fg = if enabled { argb(ON_ACCENT) } else { argb(MUTED) };
    ui.painter().rect_filled(rect, 10.0, fill);
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, 13.0, Weight::SemiBold, fg);
    enabled && resp.clicked()
}

impl ComicPanel {
    fn clamp_rect(&mut self, screen: Rect) -> Rect {
        let min_x = screen.left() + 12.0;
        let max_x = (screen.right() - PANEL_WIDTH - 12.0).max(min_x);
        let min_y = screen.top() + 56.0;
        let max_y = (screen.bottom() - PANEL_HEIGHT - 16.0).max(min_y);
        let default_pos = pos2((screen.center().x - PANEL_WIDTH * 0.5).clamp(min_x, max_x), min_y + 12.0);
        let p = self.pos.get_or_insert(default_pos);
        p.x = p.x.clamp(min_x, max_x);
        p.y = p.y.clamp(min_y, max_y);
        Rect::from_min_size(*p, vec2(PANEL_WIDTH, PANEL_HEIGHT))
    }

    /// Renders the floating Comic & Manga studio panel when `self.open` is true.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        look: &mut Look,
        session: &CanvasSession,
        ink_rgb: [f32; 3],
        backdrops: &mut Vec<f32>,
    ) {
        if !self.open {
            return;
        }
        let rect = self.clamp_rect(ctx.content_rect());

        egui::Area::new(Id::unique("comic studio panel"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_max_size(rect.size());
                ui.set_clip_rect(rect);
                panel::floating_frame(ui, look, "comic studio panel", rect, backdrops);

                // Header drag area & close button
                let header_rect = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_HEIGHT));
                let close_rect =
                    Rect::from_center_size(pos2(header_rect.right() - 20.0, header_rect.center().y), vec2(24.0, 24.0));
                let drag_rect = Rect::from_min_max(header_rect.min, pos2(close_rect.left() - 4.0, header_rect.max.y));
                let drag_resp = ui.interact(drag_rect, Id::unique("comic panel drag"), Sense::drag());
                if drag_resp.dragged()
                    && let Some(p) = self.pos.as_mut()
                {
                    *p += drag_resp.drag_delta();
                }
                text(
                    ui.painter(),
                    pos2(header_rect.left() + PANEL_PAD, header_rect.center().y),
                    Align2::LEFT_CENTER,
                    "Comic & Manga",
                    14.0,
                    Weight::SemiBold,
                    argb(TEXT),
                );
                let close_resp = ui.interact(close_rect, Id::unique("comic panel close"), Sense::click());
                if close_resp.hovered() {
                    ui.painter().circle_filled(close_rect.center(), 11.0, argb(TRACK));
                }
                text(ui.painter(), close_rect.center(), Align2::CENTER_CENTER, "×", 16.0, Weight::Medium, argb(MUTED));
                if close_resp.clicked() {
                    self.open = false;
                }

                ui.painter().line_segment(
                    [
                        pos2(rect.left() + PANEL_PAD, header_rect.bottom()),
                        pos2(rect.right() - PANEL_PAD, header_rect.bottom()),
                    ],
                    Stroke::new(1.0, argb(DIVIDER)),
                );

                let inner = Rect::from_min_max(
                    pos2(rect.left() + PANEL_PAD, header_rect.bottom() + 10.0),
                    pos2(rect.right() - PANEL_PAD, rect.bottom() - PANEL_PAD),
                );
                self.draw_body(ui, session, ink_rgb, inner);
            });
    }

    /// Renders Comic & Manga tools docked inside the right Studio Dock slot (`rect`).
    pub fn draw_docked(&mut self, ctx: &egui::Context, session: &CanvasSession, ink_rgb: [f32; 3], rect: Rect) {
        let dim = panel::chrome_dim(ctx);
        egui::Area::new(Id::unique("comic studio dock slot"))
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain(false)
            .order(Order::Middle)
            .show(ctx, |ui| {
                ui.set_max_size(rect.size());
                ui.set_clip_rect(rect);
                ui.allocate_exact_size(rect.size(), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, crate::look::receded(argb(panel::DOCK_FILL), dim));
                ui.painter().line_segment(
                    [pos2(rect.left(), rect.top()), pos2(rect.left(), rect.bottom())],
                    Stroke::new(1.0, argb(panel::DOCK_EDGE)),
                );
                ui.painter().line_segment(
                    [pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)],
                    Stroke::new(1.0, argb(panel::DOCK_EDGE)),
                );
                let inner = Rect::from_min_max(
                    pos2(rect.left() + 10.0, rect.top() + 8.0),
                    pos2(rect.right() - 10.0, rect.bottom() - 10.0),
                );
                self.draw_body(ui, session, ink_rgb, inner);
            });
    }

    fn draw_body(&mut self, ui: &mut Ui, session: &CanvasSession, ink_rgb: [f32; 3], inner: Rect) {
        let active_layer = session.layers().into_iter().find(|l| l.current);
        let can_draw = active_layer.as_ref().is_some_and(|l| !l.locked);
        let info = session.info();
        let (cw, ch) = (info.width.max(1) as f32, info.height.max(1) as f32);

        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_max_width(inner.width());
            ui.style_mut().spacing.item_spacing = vec2(6.0, 5.0);
            ui.style_mut().spacing.slider_width = (inner.width() - 128.0).clamp(80.0, 136.0);
            let tab_w = ((inner.width() - 12.0) / 3.0).floor();
            ui.horizontal(|ui| {
                if pill_button(ui, "Balloon", self.tab == ComicTab::Balloon, tab_w, TAB_HEIGHT) {
                    self.tab = ComicTab::Balloon;
                }
                if pill_button(ui, "Panels", self.tab == ComicTab::Panels, tab_w, TAB_HEIGHT) {
                    self.tab = ComicTab::Panels;
                }
                if pill_button(ui, "Tone", self.tab == ComicTab::Tone, tab_w, TAB_HEIGHT) {
                    self.tab = ComicTab::Tone;
                }
            });

            ui.add_space(2.0);
            let layer_id = active_layer.as_ref().map(|l| l.id);
            let ink_rgba = ink_to_rgba(ink_rgb);
            let half = ((inner.width() - 6.0) * 0.5).floor();

            egui::ScrollArea::vertical()
                .id_salt("comic body scroll")
                .auto_shrink([false, false])
                .max_height((inner.height() - TAB_HEIGHT - 44.0).max(80.0))
                .show(ui, |ui| {
                    ui.set_max_width(inner.width());
                    match self.tab {
                        ComicTab::Balloon => {
                            ui.horizontal(|ui| {
                                if pill_button(ui, "Rounded", self.shape == ComicBalloonShape::Rounded, half, 24.0) {
                                    self.shape = ComicBalloonShape::Rounded;
                                }
                                if pill_button(ui, "Ellipse", self.shape == ComicBalloonShape::Ellipse, half, 24.0) {
                                    self.shape = ComicBalloonShape::Ellipse;
                                }
                            });
                            ui.horizontal(|ui| {
                                if pill_button(ui, "White fill", self.fill_white, half, 24.0) {
                                    self.fill_white = true;
                                }
                                if pill_button(ui, "Outline only", !self.fill_white, half, 24.0) {
                                    self.fill_white = false;
                                }
                            });
                            ui.horizontal(|ui| {
                                if pill_button(
                                    ui,
                                    if self.tail { "Tail: On" } else { "Tail: Off" },
                                    self.tail,
                                    inner.width(),
                                    24.0,
                                ) {
                                    self.tail = !self.tail;
                                }
                            });
                            ui.add(
                                egui::Slider::new(&mut self.stroke_width, 0.0..=16.0).text("Line").fixed_decimals(1),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.width_pct, 12.0..=90.0).text("Width %").fixed_decimals(0),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.height_pct, 10.0..=80.0).text("Height %").fixed_decimals(0),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.center_x_pct, 10.0..=90.0)
                                    .text("Pos X %")
                                    .fixed_decimals(0),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.center_y_pct, 10.0..=90.0)
                                    .text("Pos Y %")
                                    .fixed_decimals(0),
                            );
                            if self.tail {
                                ui.add(
                                    egui::Slider::new(&mut self.tail_x_pct, 5.0..=95.0)
                                        .text("Tail X %")
                                        .fixed_decimals(0),
                                );
                                ui.add(
                                    egui::Slider::new(&mut self.tail_y_pct, 5.0..=95.0)
                                        .text("Tail Y %")
                                        .fixed_decimals(0),
                                );
                            }
                        }
                        ComicTab::Panels => {
                            ui.add(egui::Slider::new(&mut self.rows, 1..=6).text("Rows"));
                            ui.add(egui::Slider::new(&mut self.cols, 1..=6).text("Columns"));
                            ui.add(egui::Slider::new(&mut self.gutter, 0.0..=80.0).text("Gutter px").fixed_decimals(0));
                            ui.add(
                                egui::Slider::new(&mut self.thickness, 1.0..=24.0).text("Border px").fixed_decimals(1),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.margin_pct, 0.0..=20.0).text("Margin %").fixed_decimals(0),
                            );
                            ui.colored_label(argb(MUTED), "Draws borders within active selection or canvas margin.");
                        }
                        ComicTab::Tone => {
                            ui.horizontal(|ui| {
                                if pill_button(ui, "Black dots", !self.use_ink_color, half, 24.0) {
                                    self.use_ink_color = false;
                                }
                                if pill_button(ui, "Active ink", self.use_ink_color, half, 24.0) {
                                    self.use_ink_color = true;
                                }
                            });
                            ui.add(
                                egui::Slider::new(&mut self.angle_deg, 0.0..=90.0).text("Angle °").fixed_decimals(0),
                            );
                            ui.add(egui::Slider::new(&mut self.spacing, 3.0..=32.0).text("Spacing").fixed_decimals(1));
                            ui.add(
                                egui::Slider::new(&mut self.dot_ratio, 0.1..=0.9).text("Dot size").fixed_decimals(2),
                            );
                            ui.add(egui::Slider::new(&mut self.tone, 16..=255).text("Opacity"));
                            ui.colored_label(argb(MUTED), "Restricts tone pattern to active selection if any.");
                        }
                    }
                });

            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| match self.tab {
                ComicTab::Balloon => {
                    if action_button(ui, "Add Balloon", can_draw, inner.width())
                        && let Some(id) = layer_id
                    {
                        let bw = cw * (self.width_pct / 100.0);
                        let bh = ch * (self.height_pct / 100.0);
                        let bx = cw * (self.center_x_pct / 100.0) - bw * 0.5;
                        let by = ch * (self.center_y_pct / 100.0) - bh * 0.5;
                        let spec = ComicBalloonSpec {
                            shape: self.shape,
                            bounds: [bx, by, bw, bh],
                            tail: self.tail.then_some([cw * (self.tail_x_pct / 100.0), ch * (self.tail_y_pct / 100.0)]),
                            fill: if self.fill_white { [255, 255, 255, 255] } else { [0, 0, 0, 0] },
                            stroke_color: ink_rgba,
                            stroke_width: self.stroke_width,
                        };
                        _ = session.apply_comic_balloon(id, spec);
                    }
                }
                ComicTab::Panels => {
                    if action_button(ui, "Draw Panel Grid", can_draw, inner.width())
                        && let Some(id) = layer_id
                    {
                        let mx = cw * (self.margin_pct / 100.0);
                        let my = ch * (self.margin_pct / 100.0);
                        let spec = ComicFrameSpec {
                            bounds: [mx, my, (cw - mx * 2.0).max(8.0), (ch - my * 2.0).max(8.0)],
                            rows: self.rows,
                            cols: self.cols,
                            gutter: self.gutter,
                            thickness: self.thickness,
                            color: ink_rgba,
                        };
                        _ = session.apply_comic_frames(id, spec);
                    }
                }
                ComicTab::Tone => {
                    if action_button(ui, "Apply Screentone", can_draw, inner.width())
                        && let Some(id) = layer_id
                    {
                        let spec = ComicScreentoneSpec {
                            bounds: [0.0, 0.0, cw, ch],
                            angle_deg: self.angle_deg,
                            spacing: self.spacing,
                            dot_ratio: self.dot_ratio,
                            tone: self.tone,
                            color: if self.use_ink_color { ink_rgba } else { [0, 0, 0, 255] },
                        };
                        _ = session.apply_comic_screentone(id, spec);
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_panel_renders_without_panicking() {
        let ctx = egui::Context::default();
        let mut look = Look::default();
        let session = CanvasSession::new(256, 256);
        let mut panel = ComicPanel { open: true, ..ComicPanel::default() };
        let mut backdrops = Vec::new();
        let dock_rect = Rect::from_min_size(pos2(980.0, 80.0), vec2(280.0, 280.0));

        for tab in [ComicTab::Balloon, ComicTab::Panels, ComicTab::Tone] {
            panel.tab = tab;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                panel.show(&ctx, &mut look, &session, [0.0, 0.0, 0.0], &mut backdrops);
                panel.draw_docked(&ctx, &session, [0.0, 0.0, 0.0], dock_rect);
            });
            for clipped in &output.shapes {
                if clipped.shape.visual_bounding_rect().width() > 0.0 {
                    // Popovers must never push child controls outside their clip rect.
                    assert!(
                        clipped.clip_rect.right() <= 1280.0 && clipped.clip_rect.left() >= 0.0,
                        "clip_rect out of window bounds: {:?}",
                        clipped.clip_rect
                    );
                }
            }
            output.textures_delta.clear();
        }
        assert!(!backdrops.is_empty());
    }
}
