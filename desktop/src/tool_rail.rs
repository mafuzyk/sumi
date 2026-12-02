//! Vertical studio Tool Rail along the canvas edge (CSP/Krita workflow + 1-click ibisPaint
//! modes: Bucket fill, Lasso Fill, Lasso Erase, Magic Wand, Selection, Transform, Eyedropper,
//! Text, Symmetry/Ruler, and Comic).

use egui::{Align2, Id, Order, Rect, Sense, Stroke, pos2, vec2};
use sumi_core::{LassoAction, ToolKind};

use crate::icons::{self, Icon};
use crate::look::{Look, Themed, Weight, argb, pc, receded, text};
use crate::panel;

/// Tool Rail width in logical points and minimum window width required to show it beside the canvas.
pub const TOOL_RAIL_WIDTH: f32 = 52.0;
pub const TOOL_RAIL_MIN_WIDTH: f32 = 720.0;

const ICON_SIZE: f32 = 36.0;
const BUTTON_W: f32 = 42.0;
const BUTTON_H: f32 = 38.0;
const BUTTON_GAP: f32 = 4.0;

const HOVER_FILL: Themed = Themed(0xFF3E383C, 0xFFE5DDD0);
const PRESS_FILL: Themed = Themed(0xFF4C4449, 0xFFD9CFC1);
const BADGE_BG: Themed = Themed(0xFF211E20, 0xFFFBF8F3);

/// Tool chosen by clicking a slot on [`show`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RailTool {
    Paint,
    Smudge,
    Erase,
    BlurBrush,
    Shape,
    Bucket,
    LassoFill,
    SurroundingFill,
    LassoErase,
    SurroundingErase,
    Eyedropper,
    Text,
    Symmetry,
    SymmetryEdit,
    Comic,
}

/// Live workspace state reflected in the Tool Rail highlights.
#[derive(Clone, Copy, Default)]
pub struct RailState {
    pub active_paint_tool: Option<ToolKind>,
    pub include_paint_tools: bool,
    pub studio_dock_shown: bool,
    pub blur_brush: bool,
    pub shape_tool: bool,
    pub bucket: bool,
    pub lasso: Option<LassoAction>,
    pub eyedropper: bool,
    pub guide_on: bool,
    pub comic_open: bool,
    pub model: bool,
}

/// Computes the Tool Rail rectangle where all tools fit. Smaller windows use the Tools menu.
pub fn rect(window: Rect, top_inset: f32, right_handed: bool, colours_dock: Option<Rect>) -> Option<Rect> {
    if window.width() < TOOL_RAIL_MIN_WIDTH {
        return None;
    }
    let left = if right_handed { window.right() - TOOL_RAIL_WIDTH } else { window.left() };
    let area = Rect::from_min_max(pos2(left, window.top() + top_inset), pos2(left + TOOL_RAIL_WIDTH, window.bottom()));
    let fits = area.height() >= 16.0 + 2.0 * 9.0 + 10.0 * BUTTON_GAP + 11.0 * 28.0;
    (fits && !colours_dock.is_some_and(|dock| dock.intersects(area))).then_some(area)
}

pub fn set_shown_at(ctx: &egui::Context, rect: Option<Rect>) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("tool rail rect"), rect));
}

pub fn shown_at(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Option<Rect>>(Id::unique("tool rail rect")).flatten())
}

#[derive(Clone, Copy)]
enum Badge {
    None,
    FillDot,
    Minus,
}

struct Slot {
    tool: RailTool,
    icon: &'static Icon,
    name: &'static str,
    tip: &'static str,
    active: bool,
    badge: Badge,
    divider_before: bool,
}

fn slots(state: &RailState) -> Vec<Slot> {
    let mut slots = Vec::with_capacity(12);
    if state.include_paint_tools {
        slots.extend([
            Slot {
                tool: RailTool::Paint,
                icon: &icons::BRUSH,
                name: "Paint",
                tip: "Paint (default: B) — tap again for brushes",
                active: state.active_paint_tool == Some(ToolKind::Paint),
                badge: Badge::None,
                divider_before: false,
            },
            Slot {
                tool: RailTool::Smudge,
                icon: &icons::SMUDGE,
                name: "Smudge",
                tip: "Smudge — tap again for brushes",
                active: state.active_paint_tool == Some(ToolKind::Smudge),
                badge: Badge::None,
                divider_before: false,
            },
            Slot {
                tool: RailTool::Erase,
                icon: &icons::ERASE,
                name: "Erase",
                tip: "Erase (default: E) — tap again for brushes",
                active: state.active_paint_tool == Some(ToolKind::Erase),
                badge: Badge::None,
                divider_before: false,
            },
        ]);
    }
    slots.extend([
        Slot {
            tool: RailTool::BlurBrush,
            icon: &icons::ADJUST_BLUR,
            name: "Blur Brush",
            tip: "Blur Brush (paint localized Gaussian Blur)",
            active: state.blur_brush,
            badge: Badge::None,
            divider_before: false,
        },
        Slot {
            tool: RailTool::Shape,
            icon: &icons::SHAPE_SQUARE,
            name: "Geometric Shapes",
            tip: "Geometric Shape (Line, Polyline, Bezier, Ellipse, Rect, Polygon, Star, Arrow)",
            active: state.shape_tool,
            badge: Badge::None,
            divider_before: true,
        },
        Slot {
            tool: RailTool::Bucket,
            icon: &icons::COLOR_FILL,
            name: "Bucket Fill",
            tip: "Bucket Fill (click canvas to fill)",
            active: state.bucket,
            badge: Badge::None,
            divider_before: false,
        },
    ]);

    if !state.model {
        slots.push(Slot {
            tool: RailTool::LassoFill,
            icon: &icons::FREEHAND,
            name: "Lasso Fill",
            tip: "Lasso Fill (right-click for Surrounding Fill)",
            active: matches!(state.lasso, Some(LassoAction::Fill | LassoAction::SurroundingFill)),
            badge: Badge::FillDot,
            divider_before: false,
        });
        slots.push(Slot {
            tool: RailTool::LassoErase,
            icon: &icons::FREEHAND,
            name: "Lasso Erase",
            tip: "Lasso Erase (right-click for Surrounding Erase)",
            active: matches!(state.lasso, Some(LassoAction::Erase | LassoAction::SurroundingErase)),
            badge: Badge::Minus,
            divider_before: false,
        });
    }

    slots.extend([
        Slot {
            tool: RailTool::Eyedropper,
            icon: &icons::GESTURE_EYEDROPPER,
            name: "Eyedropper",
            tip: "Eyedropper",
            active: state.eyedropper,
            badge: Badge::None,
            divider_before: true,
        },
        Slot {
            tool: RailTool::Text,
            icon: &icons::TEXT_LAYER,
            name: "Add Text",
            tip: "Add Text",
            active: false,
            badge: Badge::None,
            divider_before: false,
        },
        Slot {
            tool: RailTool::Symmetry,
            icon: &icons::GUIDE_SYMMETRY,
            name: "Ruler / Guide",
            tip: "Ruler / Guide (right-click to configure)",
            active: state.guide_on,
            badge: Badge::None,
            divider_before: false,
        },
    ]);
    if !state.studio_dock_shown {
        slots.push(Slot {
            tool: RailTool::Comic,
            icon: &icons::SHAPE_ELLIPSE,
            name: "Comic & Manga Tools",
            tip: "Comic & Manga Tools",
            active: state.comic_open,
            badge: Badge::None,
            divider_before: false,
        });
    }
    slots
}

fn alternate(tool: RailTool, state: &RailState) -> Option<(RailTool, &'static str, bool)> {
    match tool {
        RailTool::LassoFill => {
            Some((RailTool::SurroundingFill, "Surrounding Fill", state.lasso == Some(LassoAction::SurroundingFill)))
        }
        RailTool::LassoErase => {
            Some((RailTool::SurroundingErase, "Surrounding Erase", state.lasso == Some(LassoAction::SurroundingErase)))
        }
        RailTool::Symmetry => Some((RailTool::SymmetryEdit, "Configure Ruler / Guide…", false)),
        _ => None,
    }
}

pub fn tools_menu(response: &egui::Response, state: &RailState) -> Option<RailTool> {
    egui::Popup::menu(response)
        .show(|ui| {
            for slot in slots(state) {
                if slot.divider_before {
                    ui.separator();
                }
                let alternative = alternate(slot.tool, state);
                if ui.selectable_label(slot.active && !alternative.is_some_and(|(_, _, on)| on), slot.name).clicked() {
                    ui.close();
                    return Some(slot.tool);
                }
                if let Some((tool, name, on)) = alternative
                    && ui.selectable_label(on, name).clicked()
                {
                    ui.close();
                    return Some(tool);
                }
            }
            None
        })
        .and_then(|result| result.inner)
}

/// Draws the docked vertical Tool Rail at `area` and returns any clicked [`RailTool`].
pub fn show(
    ctx: &egui::Context,
    look: &mut Look,
    area: Rect,
    right_handed: bool,
    state: &RailState,
) -> Option<RailTool> {
    let dim = panel::chrome_dim(ctx);
    let slots = slots(state);

    let mut chosen = None;
    egui::Area::new(Id::unique("sumi tool rail"))
        .fixed_pos(area.min)
        .default_size(area.size())
        .constrain(false)
        .fade_in(false)
        .order(Order::Middle)
        .show(ctx, |ui| {
            ui.set_max_size(area.size());
            ui.allocate_exact_size(area.size(), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(area, 0.0, receded(argb(panel::DOCK_FILL), dim));
            let edge_x = if right_handed { area.left() + 0.5 } else { area.right() - 0.5 };
            painter.line_segment(
                [pos2(edge_x, area.top()), pos2(edge_x, area.bottom())],
                Stroke::new(1.0, argb(panel::DOCK_EDGE)),
            );

            let dividers = slots.iter().filter(|s| s.divider_before).count() as f32;
            let gaps = slots.len().saturating_sub(1) as f32;
            let avail_h = (area.height() - 16.0 - dividers * 9.0 - gaps * BUTTON_GAP).max(80.0);
            let btn_h = (avail_h / slots.len().max(1) as f32).clamp(28.0, BUTTON_H);
            let icon_size = (btn_h * 0.95).clamp(26.0, ICON_SIZE);
            let btn_w = BUTTON_W.min(area.width() - 8.0);

            let mut y = area.top() + 8.0;
            for slot in &slots {
                if slot.divider_before {
                    painter.line_segment(
                        [pos2(area.left() + 8.0, y + 3.0), pos2(area.right() - 8.0, y + 3.0)],
                        Stroke::new(1.0, argb(panel::DOCK_EDGE)),
                    );
                    y += 9.0;
                }
                let btn = Rect::from_center_size(pos2(area.center().x, y + btn_h * 0.5), vec2(btn_w, btn_h));
                let resp = ui
                    .interact(btn, ui.scope_id().with(("rail slot", slot.tool)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(slot.tip);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, slot.active, slot.name));

                let pressed = resp.is_pointer_button_down_on();
                let visual = if pressed { btn.shrink(1.0) } else { btn };
                if slot.active {
                    painter.rect_filled(visual, 9.0, argb(pc::ACTIVE));
                } else if pressed {
                    painter.rect_filled(visual, 9.0, argb(PRESS_FILL));
                } else if resp.hovered() {
                    painter.rect_filled(visual, 9.0, argb(HOVER_FILL));
                }
                if resp.has_focus() {
                    painter.rect_stroke(
                        btn.shrink(1.0),
                        9.0,
                        Stroke::new(1.0, argb(pc::TEXT)),
                        egui::StrokeKind::Inside,
                    );
                }

                let ink = if slot.active { argb(pc::ACCENT_INK) } else { argb(pc::BAR_TEXT) };
                look.icon(ui, slot.icon, visual.center(), icon_size, ink);

                match slot.badge {
                    Badge::None => {}
                    Badge::FillDot => {
                        let c = pos2(visual.right() - 7.0, visual.bottom() - 7.0);
                        painter.circle_filled(c, 5.5, argb(BADGE_BG));
                        painter.circle_filled(
                            c,
                            3.5,
                            if slot.active { argb(pc::ACCENT_INK) } else { argb(pc::ACTIVE) },
                        );
                    }
                    Badge::Minus => {
                        let c = pos2(visual.right() - 7.0, visual.bottom() - 7.0);
                        painter.circle_filled(c, 5.5, argb(BADGE_BG));
                        text(painter, c, Align2::CENTER_CENTER, "-", 12.0, Weight::Bold, ink);
                    }
                }

                if resp.clicked() {
                    chosen = Some(slot.tool);
                } else if resp.secondary_clicked() {
                    chosen = alternate(slot.tool, state).map(|(tool, _, _)| tool).or(chosen);
                }

                y += btn_h + BUTTON_GAP;
            }
        });

    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_rail_renders_all_slots_without_panicking() {
        let ctx = egui::Context::default();
        crate::look::install_fonts(&ctx);
        let mut look = Look::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
        let area = rect(screen, 70.0, false, None).expect("wide screen fits tool rail");
        let state = RailState { bucket: true, guide_on: true, ..RailState::default() };

        let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut fired = None;
        let mut output = ctx.run_ui(raw, |ui| {
            fired = show(ui.ctx(), &mut look, area, false, &state);
        });
        output.textures_delta.clear();
        assert_eq!(fired, None);
    }

    #[test]
    fn tool_rail_avoids_duplicating_top_bar_or_studio_comic_tab() {
        let docked_rail =
            slots(&RailState { include_paint_tools: true, studio_dock_shown: true, ..RailState::default() });
        assert!(docked_rail.iter().any(|s| s.tool == RailTool::Paint));
        assert!(docked_rail.iter().any(|s| s.tool == RailTool::Smudge));
        assert!(docked_rail.iter().any(|s| s.tool == RailTool::Erase));
        assert!(!docked_rail.iter().any(|s| s.tool == RailTool::Comic));

        let compact_menu =
            slots(&RailState { include_paint_tools: false, studio_dock_shown: false, ..RailState::default() });
        assert!(!compact_menu.iter().any(|s| s.tool == RailTool::Paint));
        assert!(compact_menu.iter().any(|s| s.tool == RailTool::Comic));
    }
}
