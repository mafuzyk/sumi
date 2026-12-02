//! ColorDrop, as the Android app's (ui/ColorDropUi.kt): a colour dragged from the colour button
//! (or a palette's swatch) and let go on the canvas fills the area around where it lands. The band
//! under the top bar then offers, for a moment, to continue filling: each touch on the canvas
//! fills (the shared touches do that), one slid across the screen changing the threshold, until
//! the band's tick. Held still a moment while dragged, the colour comes to rest where it is and a
//! slide sets the threshold, the fill shown as it goes (the core's `ColourDrag` says when).
//! Dragged, the colour is drawn as the core's `ColourBlob` works it out: a drop pulled out of the
//! colour button that lets go and follows as a ball. Its fill spreads in (the core's
//! `pour_drop`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use sumi_core::{BlobShape, CanvasSession, ColourBlob, ColourDrag, DragStep, Fill, PourOptions, PourSource};

use crate::colours::{of_hex, srgb};
use crate::look::{Themed, Weight, argb, pc, text};
use crate::overlays::ease;

/// A press moved this far (points) drags the colour out.
const SLOP: f32 = 8.0;
/// A press held still this long is a hold.
const HOLD: Duration = Duration::from_millis(400);
/// How long the band offers to continue filling after a drop.
const OFFERED: Duration = Duration::from_millis(2500);
const SLIDE: f32 = 0.3;
const BAND_HEIGHT: f32 = 36.0;
const ROW_HEIGHT: f32 = 24.0;
const LINE_HEIGHT: f32 = 4.0;
pub const BUCKET_COMPACT_WIDTH: f32 = 580.0;
/// The band, translucent over the canvas, and the threshold's row under it.
const BAND_FILL: Themed = Themed(0xD63B3B3B, 0xD6EEEEEE);
const ROW_FILL: Themed = Themed(0xCC4A4A4A, 0xCCDCDCDC);
const PILL_FILL: Themed = Themed(0xFF4C4549, 0xFFE3DACE);
const PILL_EDGE: Themed = crate::panel::DOCK_EDGE;
const INK: Themed = Themed(0xFFC5C5C5, 0xFF222222);

/// What the band under the top bar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Band {
    None,
    Dragging,
    /// A colour was let go and filled (then): the band offers to continue filling.
    Dropped(Instant),
    Filling,
}

/// What a press on a colour that can be dragged out turned out to be, for its owner (a drag is
/// ColorDrop's own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Tap,
    Hold,
    /// It began being dragged out.
    Dragged,
}

/// A press on a colour that can be dragged out: where and when it went down, and what it has
/// turned out to be so far.
#[derive(Clone)]
struct Press {
    id: Id,
    origin: Pos2,
    since: Instant,
    held: bool,
    dragging: bool,
    /// Where it may be let go without filling (the panel it came from).
    avoid: Option<Rect>,
    /// The colour being dragged out: where it is, and whether it has come to rest.
    drag: Option<Arc<ColourDrag>>,
    /// And as it is drawn.
    blob: Option<Arc<ColourBlob>>,
}

pub struct ColourDrop {
    press: Option<Press>,
    band: Band,
    /// What the band showed, kept while it slides away.
    shown: Band,
    /// The dragged colour's dot (points) and its colour (0xRRGGBB).
    dot: Option<(Pos2, u32)>,
    /// The swatch's colour when a swatch was dropped (filling goes on with it); else the current
    /// colour.
    swatch: Option<u32>,
    /// The threshold the colour fills with (0..1), kept from one drop to the next.
    threshold: f32,
    /// The threshold is being slid: its row shows under the band.
    sliding: bool,
    /// The dragged colour came to rest and its slid threshold began filling (or was refused).
    poured: bool,
    refused: bool,
    /// The colour button's centre, as last drawn: over the bars a dragged colour shrinks the
    /// further it is from it.
    button: Option<Pos2>,
    /// ibisPaint/CSP Bucket Fill options (`expand_px`, `close_gap_px`, `source`).
    options: PourOptions,
}

impl Default for ColourDrop {
    fn default() -> ColourDrop {
        ColourDrop {
            press: None,
            band: Band::None,
            shown: Band::None,
            dot: None,
            swatch: None,
            threshold: 0.5,
            sliding: false,
            poured: false,
            refused: false,
            button: None,
            options: PourOptions::default(),
        }
    }
}

impl ColourDrop {
    /// A colour that can be dragged out at `rect`: the colour button, or a swatch (`swatch`) of
    /// colour `rgb`. Tapped, or held still when `holds`, it says so; dragged, its colour goes with
    /// the pointer as a dot and fills where it is let go below the top bar (and off `avoid`).
    #[allow(clippy::too_many_arguments)]
    pub fn source(
        &mut self,
        ui: &Ui,
        session: &CanvasSession,
        id: Id,
        rect: Rect,
        rgb: u32,
        swatch: bool,
        holds: bool,
        avoid: Option<Rect>,
    ) -> Option<Touch> {
        let mut response =
            ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if !swatch {
            response = response.on_hover_text(crate::chrome::bar_button_tip(crate::chrome::BarButton::Colour));
        }
        let ctx = ui.ctx();
        if !swatch {
            self.button = Some(rect.center());
        }
        let (at, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        // pressed and let go between two frames: a tap never seen down
        if response.clicked() && self.press.as_ref().is_none_or(|p| p.id != id) {
            return Some(Touch::Tap);
        }
        if self.press.is_none()
            && response.is_pointer_button_down_on()
            && let Some(origin) = at
        {
            self.press = Some(Press {
                id,
                origin,
                since: Instant::now(),
                held: false,
                dragging: false,
                avoid,
                drag: None,
                blob: None,
            });
        }
        let press = self.press.as_mut().filter(|p| p.id == id)?;
        let at = at.unwrap_or(press.origin);
        if !down {
            let (held, dragging) = (press.held, press.dragging);
            if dragging {
                self.let_go(ctx, session, Some(at));
            } else {
                self.press = None;
            }
            return (!held && !dragging).then_some(Touch::Tap);
        }
        if press.dragging {
            let (drag, avoid, blob) = (press.drag.clone(), press.avoid, press.blob.clone());
            let ms = ctx.input(|i| i.time) * 1000.0;
            let step = drag.as_ref().map_or(
                DragStep { dot_x: at.x, dot_y: at.y, resting: false, threshold: self.threshold, slid: false },
                |d| d.moved(at.x, at.y, ms),
            );
            let dot = pos2(step.dot_x, step.dot_y);
            // held still a moment on the artwork, off the bars, it comes to rest and fills there at
            // once (a slide then sets the threshold)
            let mut rested = false;
            if let Some((drag, due)) = drag.as_ref().and_then(|d| Some((d, d.rest_due()?))) {
                if ms >= due {
                    let ppp = ctx.pixels_per_point();
                    rested = drag.rest(
                        ms,
                        dot.y > pc::BAR_HEIGHT
                            && !avoid.is_some_and(|a| a.contains(dot))
                            && !over_bar(ctx, dot)
                            && session.pour_lands(dot.x * ppp, dot.y * ppp),
                    );
                } else {
                    ctx.request_repaint_after(Duration::from_secs_f64((due - ms) / 1000.0));
                }
            }
            if rested {
                self.pour(ctx, session, dot, rgb, self.threshold);
            }
            // poured, the fill shows instead of the dot
            self.dot = (!self.poured).then_some((dot, rgb));
            if let Some(blob) = blob {
                let button = self.button.unwrap_or(dot);
                blob.point_to(dot.x, dot.y, over_bar(ctx, dot), button.x, button.y);
            }
            if step.slid {
                self.slide(ctx, session, step, rgb);
            }
            return None;
        }
        if press.held {
            return None;
        }
        if at.distance(press.origin) > SLOP {
            press.dragging = true;
            let ms = ctx.input(|i| i.time) * 1000.0;
            // a mouse or a pen: a little wobble still rests
            press.drag = Some(ColourDrag::new(at.x, at.y, ms, true, self.threshold));
            // pulled out of the colour button's centre, or from where a swatch was pressed; a pen
            // moving the pointer drags a pen's dot
            let from = if swatch { press.origin } else { rect.center() };
            let pen = crate::pen::mouse_pen().is_some();
            let blob = ColourBlob::new(from.x, from.y, !swatch, pen, reduce_motion(), ms);
            let button = self.button.unwrap_or(from);
            blob.point_to(at.x, at.y, over_bar(ctx, at), button.x, button.y);
            press.blob = Some(blob);
            self.poured = false;
            self.refused = false;
            self.swatch = swatch.then_some(rgb);
            self.dot = Some((at, rgb));
            self.band = Band::Dragging;
            return Some(Touch::Dragged);
        }
        if holds {
            let held_for = press.since.elapsed();
            if held_for >= HOLD {
                press.held = true;
                return Some(Touch::Hold);
            }
            ctx.request_repaint_after(HOLD - held_for);
        }
        None
    }

    /// The dragged colour let go at `at` (points): below the top bar and off the panel it came
    /// from, it fills there and the band offers to go on filling for a moment.
    fn let_go(&mut self, ctx: &egui::Context, session: &CanvasSession, at: Option<Pos2>) {
        let press = self.press.take();
        let avoid = press.as_ref().and_then(|p| p.avoid);
        // come to rest, it fills where it rests (already, if its threshold was slid)
        let rested = press.and_then(|p| p.drag).map(|d| d.now()).filter(|s| s.resting).map(|s| pos2(s.dot_x, s.dot_y));
        let dot = self.dot.take();
        if std::mem::take(&mut self.poured) {
            session.pour_end(true, None);
            self.sliding = false;
            self.band = Band::Dropped(Instant::now());
            return;
        }
        let at = at
            .map(|a| rested.unwrap_or(a))
            .filter(|p| p.y > pc::BAR_HEIGHT && !avoid.is_some_and(|a| a.contains(*p)) && !over_bar(ctx, *p));
        let poured = match (at, dot) {
            (Some(at), Some((_, rgb))) => {
                let ppp = ctx.pixels_per_point();
                let [r, g, b] = of_hex(rgb);
                session.pour_drop(at.x * ppp, at.y * ppp, r, g, b, self.threshold)
            }
            _ => false,
        };
        if poured {
            session.pour_end(true, None);
            self.band = Band::Dropped(Instant::now());
        } else {
            self.band = Band::None;
        }
    }

    /// The dragged colour, at rest, slid its threshold: the fill shown with it.
    fn slide(&mut self, ctx: &egui::Context, session: &CanvasSession, step: DragStep, rgb: u32) {
        self.threshold = step.threshold;
        self.sliding = true;
        if self.poured {
            session.pour_threshold(step.threshold);
        } else {
            self.pour(ctx, session, pos2(step.dot_x, step.dot_y), rgb, step.threshold);
        }
    }

    /// The dragged colour fills where it rests, at `at` (points), unless that was refused already
    /// (a locked layer, text).
    fn pour(&mut self, ctx: &egui::Context, session: &CanvasSession, at: Pos2, rgb: u32, threshold: f32) {
        if self.refused {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let [r, g, b] = of_hex(rgb);
        self.poured = session.pour_drop(at.x * ppp, at.y * ppp, r, g, b, threshold);
        self.refused = !self.poured;
    }

    /// Continue filling's touch slid the threshold to `threshold`.
    pub fn slid(&mut self, threshold: f32) {
        self.threshold = threshold;
        self.sliding = true;
    }

    /// Continue filling's touch let go.
    pub fn filled(&mut self) {
        self.sliding = false;
    }

    /// Filling ends (the artwork closed, another mode chosen).
    /// Continue filling is on: the touches fill.
    pub fn filling(&self) -> bool {
        self.band == Band::Filling
    }

    pub fn end_filling(&mut self) {
        self.band = Band::None;
        self.sliding = false;
    }

    /// Arms click-to-flood-fill mode directly (ibisPaint bucket workflow), using the active brush
    /// colour and Sumi's flood-fill threshold slider band.
    pub fn start_filling(&mut self) {
        self.band = Band::Filling;
        self.swatch = None;
        self.sliding = false;
    }

    /// Draws the band hanging from `top` and the dragged colour's dot; keeps the touches filling
    /// with the colour (`current`, unless a swatch was dropped) while filling goes on.
    pub fn show(&mut self, ctx: &egui::Context, session: &CanvasSession, current: u32, window: Rect) {
        // a press whose colour went away (a swatch taken out, a panel closed) ends with the pointer
        if self.press.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
            let at = ctx.input(|i| i.pointer.interact_pos());
            if self.press.as_ref().is_some_and(|p| p.dragging) {
                self.let_go(ctx, session, at);
            } else {
                self.press = None;
            }
        }
        if let Band::Dropped(since) = self.band {
            match OFFERED.checked_sub(since.elapsed()) {
                Some(left) if !left.is_zero() => ctx.request_repaint_after(left),
                _ => self.band = Band::None,
            }
        }
        session.set_pour_options(self.options);
        let fill = (self.band == Band::Filling).then(|| {
            let [r, g, b] = of_hex(self.swatch.unwrap_or(current));
            Fill { r, g, b, threshold: self.threshold }
        });
        session.set_touch_filling(fill);
        if self.band != Band::None {
            self.shown = self.band;
        }
        // the dragged colour, pulled out and carried along as the core works it out
        let blob = self.press.as_ref().filter(|p| p.dragging).and_then(|p| p.blob.clone());
        if let (Some((_, rgb)), Some(blob)) = (self.dot, blob) {
            let shape = blob.shape(ctx.input(|i| i.time) * 1000.0);
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("colour drop dot")));
            paint_blob(&painter, &shape, srgb(of_hex(rgb)), ctx.pixels_per_point());
            // it springs and wobbles on its own
            ctx.request_repaint();
        }
        let out = if self.band == Band::Filling || self.shown == Band::Filling || reduce_motion() {
            if self.band == Band::None { 0.0 } else { 1.0 }
        } else {
            ease(ctx.animate_bool_with_time(Id::unique("colour drop band"), self.band != Band::None, SLIDE))
        };
        if out <= 0.0 {
            ctx.data_mut(|d| d.insert_temp(Id::unique("colour drop band rect"), None::<Rect>));
            return;
        }
        let what = self.shown;
        let lined = matches!(what, Band::Dragging | Band::Filling);
        let compact = what == Band::Filling && window.width() < BUCKET_COMPACT_WIDTH;
        let body_height = BAND_HEIGHT + if compact { 30.0 } else { 0.0 };
        let height = body_height + if self.sliding { ROW_HEIGHT } else { 0.0 } + if lined { LINE_HEIGHT } else { 0.0 };
        let top = window.top();
        let y = top - (1.0 - out) * height;
        let band_rect = Rect::from_min_size(pos2(window.left(), y), vec2(window.width(), height));
        ctx.data_mut(|d| d.insert_temp(Id::unique("colour drop band rect"), Some(band_rect.intersect(window))));
        egui::Area::new(Id::unique("colour drop band"))
            .fixed_pos(pos2(window.left(), y))
            .default_size(band_rect.size())
            .constrain(false)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_clip_rect(window);
                let band = band_rect.with_max_y(y + body_height);
                ui.allocate_rect(band_rect.intersect(window), Sense::click());
                let painter = ui.painter().clone();
                let background = if what == Band::Filling { crate::panel::DOCK_HEADER_FILL } else { BAND_FILL };
                painter.rect_filled(band, 0, argb(background));
                let ink = argb(INK);
                let blue = argb(pc::ACCENT);
                if what == Band::Filling {
                    let mut cy = band.top() + BAND_HEIGHT / 2.0;
                    let total_w = 54.0 + 10.0 + 124.0 + 6.0 + 122.0 + 6.0 + 78.0 + 6.0 + 96.0 + 10.0 + 58.0;
                    let total_w = if compact { 316.0 } else { total_w };
                    let mut x = (band.center().x - total_w / 2.0).max(band.left() + 8.0);
                    text(&painter, pos2(x, cy), Align2::LEFT_CENTER, "Bucket", 14.0, Weight::Bold, argb(pc::TEXT));
                    x += 64.0;

                    // 1) Threshold pill (minus / drag label / plus)
                    let thresh_pill = Rect::from_min_size(pos2(x, cy - 12.0), vec2(124.0, 24.0));
                    painter.rect_filled(thresh_pill, 12.0, argb(PILL_FILL));
                    painter.rect_stroke(thresh_pill, 12.0, Stroke::new(1.0, argb(PILL_EDGE)), egui::StrokeKind::Inside);
                    let t_minus = Rect::from_min_size(thresh_pill.min, vec2(22.0, 24.0));
                    let t_mid = Rect::from_min_size(pos2(t_minus.right(), thresh_pill.top()), vec2(80.0, 24.0));
                    let t_plus = Rect::from_min_size(pos2(t_mid.right(), thresh_pill.top()), vec2(22.0, 24.0));
                    text(&painter, t_minus.center(), Align2::CENTER_CENTER, "\u{2212}", 13.0, Weight::SemiBold, ink);
                    text(&painter, t_plus.center(), Align2::CENTER_CENTER, "+", 13.0, Weight::SemiBold, ink);
                    if ui
                        .interact(t_minus, ui.scope_id().with("bucket thresh minus"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.threshold = (self.threshold - 0.05).clamp(0.0, 1.0);
                        session.pour_threshold(self.threshold);
                        let [r, g, b] = of_hex(self.swatch.unwrap_or(current));
                        session.set_touch_filling(Some(Fill { r, g, b, threshold: self.threshold }));
                    }
                    let mut percent = self.threshold * 100.0;
                    let t_drag = ui
                        .put(t_mid, egui::DragValue::new(&mut percent).speed(0.5).range(0.0..=100.0).suffix("%"))
                        .on_hover_text("Flood tolerance — drag or click to type a percentage");
                    t_drag.widget_info(|| egui::WidgetInfo::slider(true, f64::from(percent), "Flood tolerance"));
                    if t_drag.changed() {
                        self.threshold = percent / 100.0;
                        session.pour_threshold(self.threshold);
                        let [r, g, b] = of_hex(self.swatch.unwrap_or(current));
                        session.set_touch_filling(Some(Fill { r, g, b, threshold: self.threshold }));
                    }
                    if ui
                        .interact(t_plus, ui.scope_id().with("bucket thresh plus"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.threshold = (self.threshold + 0.05).clamp(0.0, 1.0);
                        session.pour_threshold(self.threshold);
                        let [r, g, b] = of_hex(self.swatch.unwrap_or(current));
                        session.set_touch_filling(Some(Fill { r, g, b, threshold: self.threshold }));
                    }
                    x += 124.0 + 6.0;

                    // 2) Expand / Shrink area pill (-2..+8 px)
                    let exp_pill = Rect::from_min_size(pos2(x, cy - 12.0), vec2(122.0, 24.0));
                    painter.rect_filled(exp_pill, 12.0, argb(PILL_FILL));
                    painter.rect_stroke(exp_pill, 12.0, Stroke::new(1.0, argb(PILL_EDGE)), egui::StrokeKind::Inside);
                    let e_minus = Rect::from_min_size(exp_pill.min, vec2(22.0, 24.0));
                    let e_mid = Rect::from_min_size(pos2(e_minus.right(), exp_pill.top()), vec2(78.0, 24.0));
                    let e_plus = Rect::from_min_size(pos2(e_mid.right(), exp_pill.top()), vec2(22.0, 24.0));
                    let exp_label = match self.options.expand_px.cmp(&0) {
                        std::cmp::Ordering::Greater => format!("Expand +{}", self.options.expand_px),
                        std::cmp::Ordering::Less => format!("Expand {}", self.options.expand_px),
                        std::cmp::Ordering::Equal => "Expand 0".to_owned(),
                    };
                    text(&painter, e_minus.center(), Align2::CENTER_CENTER, "\u{2212}", 13.0, Weight::SemiBold, ink);
                    text(&painter, e_mid.center(), Align2::CENTER_CENTER, &exp_label, 11.5, Weight::Medium, ink);
                    text(&painter, e_plus.center(), Align2::CENTER_CENTER, "+", 13.0, Weight::SemiBold, ink);
                    if ui
                        .interact(e_minus, ui.scope_id().with("bucket expand minus"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.options.expand_px = (self.options.expand_px - 1).clamp(-2, 8);
                        session.set_pour_options(self.options);
                    }
                    if ui
                        .interact(e_plus, ui.scope_id().with("bucket expand plus"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.options.expand_px = (self.options.expand_px + 1).clamp(-2, 8);
                        session.set_pour_options(self.options);
                    }
                    x += 122.0 + 6.0;

                    if compact {
                        cy += 30.0;
                        x = (band.center().x - 248.0 / 2.0).max(band.left() + 8.0);
                    }

                    // 3) Close Gap cycler (Off -> 1px -> 2px -> 4px -> 6px)
                    let gap_pill = Rect::from_min_size(pos2(x, cy - 12.0), vec2(78.0, 24.0));
                    let gap_on = self.options.close_gap_px > 0;
                    painter.rect_filled(gap_pill, 12.0, if gap_on { blue } else { argb(PILL_FILL) });
                    if !gap_on {
                        painter.rect_stroke(
                            gap_pill,
                            12.0,
                            Stroke::new(1.0, argb(PILL_EDGE)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let gap_label =
                        if gap_on { format!("Gap: {}px", self.options.close_gap_px) } else { "Gap: Off".to_owned() };
                    text(
                        &painter,
                        gap_pill.center(),
                        Align2::CENTER_CENTER,
                        &gap_label,
                        11.5,
                        Weight::Medium,
                        if gap_on { argb(pc::ACCENT_INK) } else { ink },
                    );
                    if ui
                        .interact(gap_pill, ui.scope_id().with("bucket gap cycle"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Close small gaps in lineart")
                        .clicked()
                    {
                        self.options.close_gap_px = match self.options.close_gap_px {
                            0 => 1,
                            1 => 2,
                            2 | 3 => 4,
                            4 | 5 => 6,
                            _ => 0,
                        };
                        session.set_pour_options(self.options);
                    }
                    x += 78.0 + 6.0;

                    // 4) Boundary Source cycler
                    let src_pill = Rect::from_min_size(pos2(x, cy - 12.0), vec2(96.0, 24.0));
                    let src_label = match self.options.source {
                        PourSource::ActiveOrReference => "Reference",
                        PourSource::AllLayers => "All Layers",
                        PourSource::ActiveOnly => "Active Layer",
                    };
                    let src_highlight = self.options.source != PourSource::ActiveOrReference;
                    painter.rect_filled(src_pill, 12.0, if src_highlight { blue } else { argb(PILL_FILL) });
                    if !src_highlight {
                        painter.rect_stroke(
                            src_pill,
                            12.0,
                            Stroke::new(1.0, argb(PILL_EDGE)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    text(
                        &painter,
                        src_pill.center(),
                        Align2::CENTER_CENTER,
                        src_label,
                        11.5,
                        Weight::Medium,
                        if src_highlight { argb(pc::ACCENT_INK) } else { ink },
                    );
                    if ui
                        .interact(src_pill, ui.scope_id().with("bucket src cycle"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Boundary layer source (Reference, All Layers, or Active Layer)")
                        .clicked()
                    {
                        self.options.source = match self.options.source {
                            PourSource::ActiveOrReference => PourSource::AllLayers,
                            PourSource::AllLayers => PourSource::ActiveOnly,
                            PourSource::ActiveOnly => PourSource::ActiveOrReference,
                        };
                        session.set_pour_options(self.options);
                    }
                    x += 96.0 + 10.0;

                    // 5) Exit bucket mode tick button
                    let done = Rect::from_min_size(pos2(x, cy - 12.0), vec2(58.0, 24.0));
                    let label = egui::RichText::new("Done").size(11.5).color(argb(pc::ACCENT_INK));
                    if ui.put(done, egui::Button::new(label).fill(blue)).on_hover_text("Exit Bucket Fill").clicked() {
                        self.end_filling();
                        session.set_touch_filling(None);
                        ctx.request_repaint();
                    }
                } else {
                    // "ColorDrop", then the offer to continue filling
                    let name = painter.layout_no_wrap("ColorDrop".into(), Weight::Bold.font(16.5), ink).size().x;
                    let button = vec2(101.0, 20.0);
                    let left = band.center().x - (name + 13.0 + button.x) / 2.0;
                    text(
                        &painter,
                        pos2(left, band.center().y),
                        Align2::LEFT_CENTER,
                        "ColorDrop",
                        16.5,
                        Weight::Bold,
                        ink,
                    );
                    let button =
                        Rect::from_min_size(pos2(left + name + 13.0, band.center().y - button.y / 2.0), button);
                    painter.rect_filled(button, 10, blue);
                    text(
                        &painter,
                        button.center(),
                        Align2::CENTER_CENTER,
                        "Continue filling",
                        11.7,
                        Weight::Regular,
                        argb(pc::ACCENT_INK),
                    );
                    if ui.interact(button, ui.scope_id().with("colour drop button"), Sense::click()).clicked()
                        && matches!(self.band, Band::Dropped(_))
                    {
                        self.band = Band::Filling;
                        let [r, g, b] = of_hex(self.swatch.unwrap_or(current));
                        session.set_touch_filling(Some(Fill { r, g, b, threshold: self.threshold }));
                        ctx.request_repaint();
                    }
                }
                let mut below = band.bottom();
                if self.sliding {
                    let row = Rect::from_min_size(pos2(window.left(), below), vec2(window.width(), ROW_HEIGHT));
                    ui.painter().rect_filled(row, 0, argb(ROW_FILL));
                    let reading = format!("Threshold {}%", (self.threshold * 100.0).round() as i32);
                    text(ui.painter(), row.center(), Align2::CENTER_CENTER, &reading, 14.4, Weight::Regular, ink);
                    below = row.bottom();
                }
                if lined {
                    let line = Rect::from_min_size(
                        pos2(window.left(), below),
                        vec2(window.width() * self.threshold, LINE_HEIGHT),
                    );
                    ui.painter().rect_filled(line, 0, blue);
                }
            });
        if out < 1.0 {
            ctx.request_repaint();
        }
    }
}

pub fn top_bar_at(ctx: &egui::Context, bottom: f32) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("colour drop top bar bottom"), bottom));
}

pub fn band_rect(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Option<Rect>>(Id::unique("colour drop band rect")).flatten())
}

/// Whether window point `p` (points) is over one of the bars or the Layers dock: the top bar, the
/// side bar, or the dock's opaque body.
fn over_bar(ctx: &egui::Context, p: Pos2) -> bool {
    p.y <= ctx.data(|d| d.get_temp(Id::unique("colour drop top bar bottom"))).unwrap_or(pc::BAR_HEIGHT)
        || band_rect(ctx).is_some_and(|band| band.contains(p))
        || crate::panel::side_bar_shown_at(ctx).is_some_and(|bar| bar.contains(p))
        || crate::tool_rail::shown_at(ctx).is_some_and(|rail| rail.contains(p))
        || crate::panel::layers_dock_shown_at(ctx).is_some_and(|dock| dock.contains(p))
        || crate::panel::colours_dock_shown_at(ctx).is_some_and(|dock| dock.contains(p))
}

/// Fills `shape` in `colour`: its triangles, their edges smoothed by its rims drawn a pixel wide.
fn paint_blob(painter: &egui::Painter, shape: &BlobShape, colour: Color32, ppp: f32) {
    let mut mesh = egui::Mesh::default();
    for [ax, ay, bx, by, cx, cy] in shape.triangles.as_chunks::<6>().0 {
        let first = mesh.vertices.len() as u32;
        for (x, y) in [(ax, ay), (bx, by), (cx, cy)] {
            mesh.colored_vertex(pos2(*x, *y), colour);
        }
        mesh.add_triangle(first, first + 1, first + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
    for rim in &shape.rims {
        let points: Vec<Pos2> = rim.points.as_chunks::<2>().0.iter().map(|[x, y]| pos2(*x, *y)).collect();
        if points.len() > 1 {
            painter.add(egui::Shape::line(points, Stroke::new(1.0 / ppp.max(0.1), colour)));
        }
    }
}

/// Whether the system asks for less motion: Windows' animation effects turned off.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn reduce_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut on = windows::core::BOOL(1);
    // reads one BOOL into `on`, which outlives the call
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !on.as_bool()
}

/// Whether the system asks for less motion: not known here.
#[cfg(not(windows))]
pub fn reduce_motion() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::over_bar;
    use egui::{Rect, pos2};

    #[test]
    fn the_layers_dock_takes_no_pour() {
        let ctx = egui::Context::default();
        let dock = Rect::from_min_max(pos2(1140.0, 44.0), pos2(1440.0, 900.0));
        crate::panel::layers_dock_at(&ctx, Some(dock));
        assert!(over_bar(&ctx, pos2(1200.0, 300.0)), "inside the dock");
        assert!(!over_bar(&ctx, pos2(900.0, 300.0)), "the canvas beside it");
    }
}
