//! The drawing guide's editor, as the Android app's (ui/GuideUi.kt): its title with Cancel and
//! Done, the colour bar, the canvas fitted between them and the toolbar (the four kinds, the
//! kind's look and assisted drawing), the guide's handles dragged on the canvas (a perspective
//! guide's points added by a tap), the grid size typed on a keypad from its chip. The guide itself
//! is the core's (guide.rs).

use egui::{Align2, Color32, Id, Order, Pos2, Rect, Sense, Stroke, pos2, vec2};
use sumi_core::{CanvasSession, GuideInfo, GuideType, GuideUnit, SymmetryType};

use crate::adjust_panels::{kinds_switch, option_slider, options_choices, options_menu, panel, panel_rect, shown};
use crate::icons;
use crate::look::{Look, Shade, Themed, Weight, argb, text};

const TOP: Themed = Themed(0xFF1F1F1F, 0xFFE1E1E3);
const BUTTON: Themed = crate::look::pc::BAR_PILL;
const BUTTON_EDGE: Themed = Themed(0xFF383838, 0xFFDCDEDF);
const TITLE: Themed = Themed(0xFFD8D8D8, 0xFF3A3A3A);
const DONE: Themed = crate::look::pc::ACTIVE;
const NOTE: Themed = Themed(0xFF4A4A4A, 0xFFB5B5B5);
const LABEL: Themed = Themed(0xFFD0D0D0, 0xFF414141);
const OPTIONS: u32 = 0xFF303030;
const NODE_CENTRE: u32 = 0xFFB5322A;
const NODE_TURN: u32 = 0xFF30D158;
const NODE_RADIUS_X: u32 = 0xFF3E8EDE;
const NODE_RADIUS_Y: u32 = 0xFFE5A035;
const NODE_LOCKED: u32 = 0xFF7A7A7A;
/// The grid size's chip, as the Android app's slider chip.
const CHIP: Themed = crate::look::pc::BAR_PILL;
const CHIP_INK: Themed = Themed(0xFFEDEDED, 0xFF363636);
/// The grid size's keypad, frosted as measured: the sheet and its keys let a little of what is
/// under them through, blurred (dark over the dark editor: the sheet #1B1B1B, the side keys
/// #2B2B2B, the digits #525252; over the white canvas #2E2E30, #38383A, #59595B). Light, as Custom
/// Canvas's, and opaque.
const SHEET: Themed = Themed(0xE91A1A1A, 0xFFD1D3D8);
const SHEET_KEY: Themed = Themed(0x514E4E4E, 0xFFABB2BB);
const SHEET_DIGIT: Themed = Themed(0x9A757575, 0xFFFFFFFF);
const SHEET_UNIT: Themed = Themed(0xFFA0A0A1, 0xFF818C96);
const SHEET_UNIT_INK: Themed = Themed(0xFF141414, 0xFFFFFFFF);
const SHEET_INK: Themed = crate::look::pc::BAR_TEXT;
/// Its keys (150 x 79.5, 9 apart, rounded 8; narrower in a narrow window) from 51 below the sheet's top to 38 above the
/// window's foot; 30 between the units, the digits and the right-hand keys; the sheet rounded 30
/// at its top, "Length" and the size typed centred 24 below it.
const KEY_W: f32 = 150.0;
const KEY_H: f32 = 79.5;
const KEY_GAP: f32 = 9.0;
const KEY_GROUPS: f32 = 30.0;
const KEYS_TOP: f32 = 51.0;
const KEYS_FOOT: f32 = 38.0;
const SHEET_HEIGHT: f32 = KEYS_TOP + KEY_H * 4.0 + KEY_GAP * 3.0 + KEYS_FOOT;
const SHEET_CORNER: u8 = 30;
const KEYPAD_UNITS: [(GuideUnit, &str); 4] = [
    (GuideUnit::Millimeters, "Millimeters"),
    (GuideUnit::Centimeters, "Centimeters"),
    (GuideUnit::Inches, "Inches"),
    (GuideUnit::Pixels, "Pixels"),
];
/// The canvas fitted between a fifth of the window's height above and below, 40 in from the sides;
/// a press within 30 of a handle takes it.
const FIT_BAND: f32 = 0.2;
const FIT_SIDE: f32 = 40.0;
const REACH: f32 = 30.0;

/// The colour bar's stops, as the engine's (dark through blue, green, orange, red, pink, white).
const BAR: [u32; 21] = [
    0xFF05040A, 0xFF010C2C, 0xFF001857, 0xFF083984, 0xFF128BB6, 0xFF19C6CB, 0xFF1BD0B8, 0xFF2FD083, 0xFF67C064,
    0xFFBC9B4C, 0xFFCE9049, 0xFFD97644, 0xFFDA574A, 0xFFDC414D, 0xFFE53D71, 0xFFEC36AB, 0xFFF534DE, 0xFFF55CF9,
    0xFFFB92FD, 0xFFFCCAFF, 0xFFE8E1E9,
];

const KINDS: [(GuideType, &str, f32, &icons::Icon); 5] = [
    (GuideType::Grid, "2D Grid", 104.0, &icons::GUIDE_GRID),
    (GuideType::Isometric, "Isometric", 112.0, &icons::GUIDE_ISOMETRIC),
    (GuideType::Perspective, "Perspective", 124.0, &icons::CHROMA_PERSPECTIVE),
    (GuideType::Symmetry, "Symmetry", 116.0, &icons::GUIDE_SYMMETRY),
    (GuideType::StraightRuler, "Rulers", 104.0, &icons::GUIDE_GRID),
];

const RULERS: [(GuideType, &str); 6] = [
    (GuideType::StraightRuler, "Straight"),
    (GuideType::CircularRuler, "Circle"),
    (GuideType::EllipticalRuler, "Ellipse"),
    (GuideType::RadialRuler, "Radial"),
    (GuideType::ArrayRuler, "Array"),
    (GuideType::PerspectiveArrayRuler, "Persp. Array"),
];

/// A grid size slider's place for a size, and back (canvas pixels, 10 to 500).
fn size_to_slider(px: f32) -> f32 {
    ((px - 10.0) / 490.0).clamp(0.0, 1.0).sqrt()
}

fn slider_to_size(v: f32) -> f32 {
    10.0 + v * v * 490.0
}

/// What a press on the canvas took: a vanishing point (by index), the centre, turning handle, or
/// ruler scale handles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grab {
    Point(u32),
    Centre,
    Turn,
    RadiusX,
    RadiusY,
    Nothing,
}

#[derive(Default)]
pub struct GuideEditor {
    pub open: bool,
    grab: Option<Grab>,
    symmetry_open: bool,
    /// Last selected ruler subtype so clicking "Rulers" restores the user's preferred ruler.
    last_ruler: Option<GuideType>,
    /// The grid size's keypad, while it is up.
    keypad: Option<SizeKeypad>,
}

/// The grid size's keypad: what is typed (the size as it was to start with) and in which unit.
/// Each key changes the size at once; Done puts the keypad away.
struct SizeKeypad {
    typed: String,
    unit: GuideUnit,
}

impl SizeKeypad {
    /// A digit, the point, or Backspace (as the character it types, 8).
    fn key(&mut self, session: &CanvasSession, k: char) {
        match k {
            '\u{8}' => {
                if self.typed.pop().is_none() {
                    return;
                }
            }
            '.' if !self.typed.contains('.') && self.typed.len() < 7 => self.typed.push('.'),
            d if d.is_ascii_digit() && self.typed.len() < 7 => self.typed.push(d),
            _ => return,
        }
        session.set_guide_length(self.typed.clone(), self.unit);
    }

    /// A unit chosen: what was typed goes.
    fn choose(&mut self, session: &CanvasSession, unit: GuideUnit) {
        self.unit = unit;
        self.typed.clear();
        session.set_guide_length(String::new(), unit);
    }

    /// Shows it over the editor's foot, the whole width, its frost added to `glass`; returns true
    /// once Done (or the keyboard's Enter or Escape) puts it away. The keyboard types into it too.
    fn show(&mut self, ctx: &egui::Context, session: &CanvasSession, glass: &mut Vec<f32>) -> bool {
        let screen = ctx.content_rect();
        let sheet = Rect::from_min_max(pos2(screen.left(), screen.bottom() - SHEET_HEIGHT), screen.max);
        // the canvas under it blurred, as under the bars, while it lets any through; its glass goes
        // past the window's foot, so that only its top corners are rounded
        if SHEET.value() >> 24 < 0xFF {
            let corner = f32::from(SHEET_CORNER);
            let past = Rect::from_min_max(sheet.min, sheet.max + vec2(0.0, corner));
            crate::chrome::frost(glass, past, corner, ctx.pixels_per_point());
        }
        let mut done = crate::ui::escape(ctx);
        let mut keys = Vec::new();
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Text(t) => keys.extend(t.chars().filter(|c| c.is_ascii_digit() || *c == '.')),
                    egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => keys.push('\u{8}'),
                    egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => done = true,
                    _ => {}
                }
            }
        });
        for k in keys {
            self.key(session, k);
        }
        egui::Area::new(Id::unique("guide size keypad")).fixed_pos(sheet.min).order(Order::Tooltip).show(ctx, |ui| {
            // the sheet takes its own presses
            ui.allocate_rect(sheet, Sense::click());
            let corners = egui::CornerRadius { nw: SHEET_CORNER, ne: SHEET_CORNER, sw: 0, se: 0 };
            ui.painter().rect_filled(sheet, corners, argb(SHEET));
            let ink = argb(SHEET_INK);
            // "Length" 16 into a 250 wide title centred over the sheet, the size from 144 on
            let title = pos2(sheet.center().x - 125.0 + 16.0, sheet.top() + 24.0);
            text(ui.painter(), title, Align2::LEFT_CENTER, "Length", 12.0, Weight::Regular, ink);
            let typed = title + vec2(144.0, 0.0);
            text(ui.painter(), typed, Align2::LEFT_CENTER, &self.typed, 12.0, Weight::Regular, ink);
            // narrower keys where the window is too narrow for them
            let w = KEY_W.min((sheet.width() - 16.0 - KEY_GROUPS * 2.0 - KEY_GAP * 2.0) / 5.0).max(40.0);
            let block = w * 5.0 + KEY_GAP * 2.0 + KEY_GROUPS * 2.0;
            let left = sheet.center().x - block / 2.0;
            let top = sheet.top() + KEYS_TOP;
            let at = |column: f32, row: f32| pos2(column, top + (KEY_H + KEY_GAP) * row);
            let key = |label: &str, rect: Rect, fill: Themed, ink: Color32, size: f32, id: (&str, usize)| {
                ui.painter().rect_filled(rect, 8.0, argb(fill));
                text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, size, Weight::Regular, ink);
                ui.interact(rect, ui.scope_id().with(id), Sense::click()).clicked()
            };
            for (i, (unit, label)) in KEYPAD_UNITS.into_iter().enumerate() {
                let rect = Rect::from_min_size(at(left, i as f32), vec2(w, KEY_H));
                let (fill, colour) =
                    if unit == self.unit { (SHEET_UNIT, argb(SHEET_UNIT_INK)) } else { (SHEET_KEY, ink) };
                if key(label, rect, fill, colour, 16.0, ("unit", i)) {
                    self.choose(session, unit);
                }
            }
            let digits = left + w + KEY_GROUPS;
            for (r, row) in ["789", "456", "123"].into_iter().enumerate() {
                for (c, d) in row.chars().enumerate() {
                    let rect = Rect::from_min_size(at(digits + (w + KEY_GAP) * c as f32, r as f32), vec2(w, KEY_H));
                    if key(&d.to_string(), rect, SHEET_DIGIT, ink, 23.0, ("digit", r * 3 + c)) {
                        self.key(session, d);
                    }
                }
            }
            let zero = Rect::from_min_size(at(digits, 3.0), vec2(w * 2.0 + KEY_GAP, KEY_H));
            if key("0", zero, SHEET_DIGIT, ink, 23.0, ("digit", 10)) {
                self.key(session, '0');
            }
            let point = Rect::from_min_size(at(digits + (w + KEY_GAP) * 2.0, 3.0), vec2(w, KEY_H));
            if key(".", point, SHEET_DIGIT, ink, 23.0, ("digit", 11)) {
                self.key(session, '.');
            }
            let right = digits + w * 3.0 + KEY_GAP * 2.0 + KEY_GROUPS;
            if key("Backspace", Rect::from_min_size(at(right, 0.0), vec2(w, KEY_H)), SHEET_KEY, ink, 16.0, ("side", 0))
            {
                self.key(session, '\u{8}');
            }
            let finish = Rect::from_min_size(at(right, 1.0), vec2(w, KEY_H * 3.0 + KEY_GAP * 2.0));
            if key("Done", finish, SHEET_KEY, ink, 16.0, ("side", 1)) {
                done = true;
            }
        });
        done
    }
}

impl GuideEditor {
    /// Opens the editor (turning the guide on), the canvas fitted between its bars.
    pub fn begin(&mut self, ctx: &egui::Context, session: &CanvasSession) {
        if !session.guide().on {
            session.set_guide_on(true);
        }
        let screen = ctx.content_rect();
        let ppp = ctx.pixels_per_point();
        let (w, h) = (screen.width() * ppp, screen.height() * ppp);
        let band = h * FIT_BAND;
        session.guide_edit_begin(FIT_SIDE * ppp, band, w - FIT_SIDE * ppp, h - band);
        self.open = true;
        self.symmetry_open = false;
        self.keypad = None;
    }

    fn end(&mut self, session: &CanvasSession, keep: bool) {
        session.guide_edit_end(keep);
        self.open = false;
        self.symmetry_open = false;
        self.keypad = None;
    }

    /// What a press at window pixel `p` takes.
    fn grab(&mut self, session: &CanvasSession, g: &GuideInfo, p: Pos2, ppp: f32) -> Grab {
        self.symmetry_open = false;
        if g.locked {
            return Grab::Nothing;
        }
        let near = |v: &[f32]| v.first().zip(v.get(1)).is_some_and(|(&x, &y)| pos2(x, y).distance(p) <= REACH * ppp);
        if g.kind == GuideType::Perspective {
            return session.touch_vanishing_point(p.x, p.y).map_or(Grab::Nothing, Grab::Point);
        }
        if g.kind == GuideType::PerspectiveArrayRuler {
            if near(&g.vanishing) {
                return Grab::Point(0);
            }
            if near(&g.radius_handle_y) {
                return Grab::RadiusY;
            }
            if near(&g.centre) {
                return Grab::Centre;
            }
            return session.touch_vanishing_point(p.x, p.y).map_or(Grab::Nothing, Grab::Point);
        }
        if matches!(g.kind, GuideType::CircularRuler | GuideType::EllipticalRuler) && near(&g.radius_handle_x) {
            return Grab::RadiusX;
        }
        if g.kind == GuideType::EllipticalRuler && near(&g.radius_handle_y) {
            return Grab::RadiusY;
        }
        if !matches!(g.kind, GuideType::CircularRuler | GuideType::RadialRuler) && near(&g.handle) {
            Grab::Turn
        } else if near(&g.centre) {
            Grab::Centre
        } else {
            Grab::Nothing
        }
    }

    /// Shows the editor while it is open, the frost of what it shows added to `glass`; returns true
    /// when it ends.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        look: &mut Look,
        session: &CanvasSession,
        glass: &mut Vec<f32>,
    ) -> bool {
        if !self.open {
            return false;
        }
        let g = session.guide();
        if g.kind.is_ruler() {
            self.last_ruler = Some(g.kind);
        }
        let screen = ctx.content_rect();
        let ppp = ctx.pixels_per_point();
        let shift_snap = ctx.input(|i| i.modifiers.shift);
        // the canvas: handles dragged, perspective points added; nothing paints
        egui::Area::new(Id::unique("guide canvas")).fixed_pos(screen.min).order(Order::Middle).show(ctx, |ui| {
            let response = ui.allocate_rect(screen, Sense::click_and_drag());
            if response.is_pointer_button_down_on() {
                let pointer = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
                if self.grab.is_none()
                    && let Some(p) = pointer
                {
                    self.grab = Some(self.grab(session, &g, p * ppp, ppp));
                }
                if let (Some(grab), Some(p)) = (self.grab, response.interact_pointer_pos()) {
                    let p = p * ppp;
                    match grab {
                        Grab::Point(i) => _ = session.move_vanishing_point(i, p.x, p.y),
                        Grab::Centre => _ = session.move_guide_centre(p.x, p.y),
                        Grab::Turn => {
                            if shift_snap && !g.snap_angle {
                                session.set_guide_snap_angle(true);
                                session.turn_guide(p.x, p.y);
                                session.set_guide_snap_angle(false);
                            } else {
                                session.turn_guide(p.x, p.y);
                            }
                        }
                        Grab::RadiusX => _ = session.drag_guide_radius_x(p.x, p.y),
                        Grab::RadiusY => _ = session.drag_guide_radius_y(p.x, p.y),
                        Grab::Nothing => {}
                    }
                }
            } else {
                self.grab = None;
            }
            // the handles
            let node = |at: Pos2, fill: u32| {
                let c = if g.locked { NODE_LOCKED } else { fill };
                ui.painter().circle_filled(at, 7.0, Color32::WHITE);
                ui.painter().circle_filled(at, 5.0, argb(c));
            };
            if g.kind == GuideType::Perspective {
                for &[x, y] in g.vanishing.as_chunks::<2>().0 {
                    node(pos2(x, y) / ppp, NODE_CENTRE);
                }
            } else if g.kind == GuideType::PerspectiveArrayRuler {
                if let [x, y, ..] = g.vanishing.as_slice() {
                    node(pos2(*x, *y) / ppp, NODE_TURN);
                }
                if let [x, y, ..] = g.radius_handle_y.as_slice() {
                    node(pos2(*x, *y) / ppp, NODE_RADIUS_Y);
                }
                if let [x, y, ..] = g.centre.as_slice() {
                    node(pos2(*x, *y) / ppp, NODE_CENTRE);
                }
            } else {
                if !matches!(g.kind, GuideType::CircularRuler | GuideType::RadialRuler)
                    && let [x, y, ..] = g.handle.as_slice()
                {
                    node(pos2(*x, *y) / ppp, NODE_TURN);
                }
                if matches!(g.kind, GuideType::CircularRuler | GuideType::EllipticalRuler)
                    && let [x, y, ..] = g.radius_handle_x.as_slice()
                {
                    node(pos2(*x, *y) / ppp, NODE_RADIUS_X);
                }
                if g.kind == GuideType::EllipticalRuler
                    && let [x, y, ..] = g.radius_handle_y.as_slice()
                {
                    node(pos2(*x, *y) / ppp, NODE_RADIUS_Y);
                }
                if let [x, y, ..] = g.centre.as_slice() {
                    node(pos2(*x, *y) / ppp, NODE_CENTRE);
                }
            }
        });
        let mut ended = None;
        egui::Area::new(Id::unique("guide top")).fixed_pos(screen.min).order(Order::Foreground).show(ctx, |ui| {
            let band = Rect::from_min_size(screen.min, vec2(screen.width(), 82.0));
            ui.allocate_rect(band, Sense::click());
            ui.painter().rect_filled(band, 0, argb(TOP));
            text(
                ui.painter(),
                band.min + vec2(32.0, 27.0),
                Align2::LEFT_TOP,
                if g.kind.is_ruler() { "Drawing Rulers" } else { "Drawing Guides" },
                20.0,
                Weight::Bold,
                argb(TITLE),
            );
            let done = Rect::from_min_size(pos2(band.right() - 20.0 - 44.0, band.top() + 20.0), vec2(44.0, 44.0));
            let cancel = Rect::from_min_size(pos2(done.left() - 13.0 - 73.0, band.top() + 20.0), vec2(73.0, 43.0));
            let lock_btn = Rect::from_min_size(pos2(cancel.left() - 12.0 - 74.0, band.top() + 20.0), vec2(74.0, 43.0));
            let snap_btn =
                Rect::from_min_size(pos2(lock_btn.left() - 10.0 - 84.0, band.top() + 20.0), vec2(84.0, 43.0));
            for (rect, label, active, id) in [
                (snap_btn, "Snap 15°", g.snap_angle, "snap angle"),
                (lock_btn, if g.locked { "Locked" } else { "Lock" }, g.locked, "lock guide"),
            ] {
                let fill = if active { argb(DONE) } else { argb(BUTTON) };
                let ink = if active { argb(crate::look::pc::ACCENT_INK) } else { argb(TITLE) };
                ui.painter().rect_filled(rect, 21.5, fill);
                ui.painter().rect_stroke(rect, 21.5, Stroke::new(1.0, argb(BUTTON_EDGE)), egui::StrokeKind::Inside);
                text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, 14.0, Weight::Medium, ink);
                if ui.interact(rect, ui.scope_id().with(id), Sense::click()).clicked() {
                    if id == "snap angle" {
                        session.set_guide_snap_angle(!g.snap_angle);
                    } else {
                        session.set_guide_locked(!g.locked);
                    }
                }
            }
            ui.painter().rect_filled(cancel, 21.5, argb(BUTTON));
            ui.painter().rect_stroke(cancel, 21.5, Stroke::new(1.0, argb(BUTTON_EDGE)), egui::StrokeKind::Inside);
            text(ui.painter(), cancel.center(), Align2::CENTER_CENTER, "Cancel", 17.0, Weight::Regular, argb(TITLE));
            if ui.interact(cancel, ui.scope_id().with("cancel"), Sense::click()).clicked() {
                ended = Some(false);
            }
            ui.painter().circle_filled(done.center(), 22.0, argb(DONE));
            look.icon(ui, &icons::DONE_TICK, done.center(), 40.0, argb(crate::look::pc::ACCENT_INK));
            if ui.interact(done, ui.scope_id().with("done"), Sense::click()).clicked() {
                ended = Some(true);
            }
            // the colour bar
            let bar = Rect::from_min_size(pos2(screen.left(), screen.top() + 84.0), vec2(screen.width(), 10.0));
            colour_bar(ui, bar, g.hue);
            let response = ui.interact(bar, ui.scope_id().with("colour bar"), Sense::click_and_drag());
            if let Some(p) = response.interact_pointer_pos()
                && response.is_pointer_button_down_on()
            {
                let hue = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                session.set_guide_look(g.opacity, g.thickness, g.size, hue);
            }
            if g.kind == GuideType::Perspective && g.vanishing.is_empty() {
                let note = Rect::from_min_size(pos2(screen.left(), screen.top() + 94.0), vec2(screen.width(), 24.0));
                ui.painter().rect_filled(note, 0, argb(NOTE));
                text(
                    ui.painter(),
                    note.center(),
                    Align2::CENTER_CENTER,
                    "Tap to create vanishing points",
                    12.0,
                    Weight::Regular,
                    argb(TITLE),
                );
            }
        });
        self.toolbar(ctx, look, session, &g, screen);
        // the grid size's keypad over the toolbar, while the kind has a grid or spacing
        if !matches!(g.kind, GuideType::Grid | GuideType::Isometric | GuideType::ArrayRuler | GuideType::StraightRuler)
        {
            self.keypad = None;
        }
        if let Some(keypad) = self.keypad.as_mut()
            && keypad.show(ctx, session, glass)
        {
            self.keypad = None;
        }
        if let Some(keep) = ended {
            self.end(session, keep);
            return true;
        }
        false
    }

    /// The toolbar: the five top-level tabs (classic guides + Rulers), optional ruler-subtype bar,
    /// then the kind's look and assisted drawing.
    fn toolbar(&mut self, ctx: &egui::Context, look: &mut Look, session: &CanvasSession, g: &GuideInfo, screen: Rect) {
        let wide = screen.width() > screen.height();
        let ruler_extra = if g.kind.is_ruler() { 38.0 } else { 0.0 };
        let (w, h) = if wide { (screen.width() - 16.0, 137.0 + ruler_extra) } else { (652.0, 199.0 + ruler_extra) };
        let rect = panel_rect(screen, w, h);
        let mut options_button = Rect::NOTHING;
        let set_look =
            |opacity: f32, thickness: f32, size: f32| _ = session.set_guide_look(opacity, thickness, size, g.hue);
        panel(ctx, "guide toolbar", rect, |ui| {
            let kinds: Vec<(&str, f32, &icons::Icon)> = KINDS.iter().map(|k| (k.1, k.2, k.3)).collect();
            let chosen =
                if g.kind.is_ruler() { KINDS.len() - 1 } else { KINDS.iter().position(|k| k.0 == g.kind).unwrap_or(0) };
            if let Some(i) = kinds_switch(ui, look, pos2(rect.center().x, rect.top() + 16.0), 580.0, &kinds, chosen)
                && let Some(k) = KINDS.get(i)
            {
                let next = if i == KINDS.len() - 1 { self.last_ruler.unwrap_or(GuideType::StraightRuler) } else { k.0 };
                session.set_guide_kind(next);
                self.symmetry_open = false;
            }
            if g.kind.is_ruler() {
                let pill_h = 28.0;
                let pill_w = 96.0;
                let gap = 6.0;
                let total = RULERS.len() as f32 * pill_w + (RULERS.len().saturating_sub(1)) as f32 * gap;
                let start_x = rect.center().x - total / 2.0;
                let y = rect.top() + 56.0;
                for (i, (rkind, label)) in RULERS.iter().enumerate() {
                    let pr = Rect::from_min_size(pos2(start_x + i as f32 * (pill_w + gap), y), vec2(pill_w, pill_h));
                    let active = g.kind == *rkind;
                    let fill = if active { argb(DONE) } else { argb(BUTTON) };
                    let ink = if active { argb(crate::look::pc::ACCENT_INK) } else { argb(LABEL) };
                    ui.painter().rect_filled(pr, 14.0, fill);
                    text(ui.painter(), pr.center(), Align2::CENTER_CENTER, label, 13.0, Weight::Medium, ink);
                    if ui.interact(pr, ui.scope_id().with(("ruler kind", i)), Sense::click()).clicked() {
                        session.set_guide_kind(*rkind);
                    }
                }
            }
            let (slider_w, gap) = if wide { (257.0, 19.0) } else { (300.0, 20.0) };
            let row_top = if wide {
                rect.top() + 16.0 + 34.0 + 16.0 + ruler_extra
            } else {
                rect.top() + 14.0 + 34.0 + 14.0 + ruler_extra
            };
            let left = if wide { rect.left() + 16.0 } else { rect.center().x - 310.0 };
            if let Some(v) = option_slider(
                ui,
                pos2(left, row_top),
                slider_w,
                "Opacity",
                g.opacity,
                &shown(g.opacity, true),
                false,
                LABEL,
            ) {
                set_look(v, g.thickness, g.size);
            }
            if let Some(v) = option_slider(
                ui,
                pos2(left + slider_w + gap, row_top),
                slider_w,
                "Thickness",
                g.thickness,
                &shown(g.thickness, true),
                false,
                LABEL,
            ) {
                set_look(g.opacity, v, g.size);
            }
            // the third: the grid's size, ruler parameter, or symmetry's options
            let (third, third_top) =
                if wide { (left + (slider_w + gap) * 2.0, row_top) } else { (left, row_top + 54.0 + 8.0) };
            match g.kind {
                GuideType::Grid | GuideType::Isometric | GuideType::StraightRuler => {
                    let slider_label = if g.kind == GuideType::StraightRuler { "Tick spacing" } else { "Grid size" };
                    if let Some(v) = option_slider(
                        ui,
                        pos2(third, third_top),
                        slider_w,
                        slider_label,
                        size_to_slider(g.size),
                        "",
                        false,
                        LABEL,
                    ) {
                        set_look(g.opacity, g.thickness, slider_to_size(v));
                    }
                    if size_chip(ui, pos2(third, third_top), slider_w, &g.size_label) {
                        self.keypad = Some(SizeKeypad { typed: g.size_text.clone(), unit: g.unit });
                    }
                }
                GuideType::CircularRuler | GuideType::EllipticalRuler => {
                    let norm = ((g.radius_x - 16.0) / 784.0).clamp(0.0, 1.0);
                    let lbl = format!("{}px", g.radius_x.round() as u32);
                    if let Some(v) = option_slider(
                        ui,
                        pos2(third, third_top),
                        slider_w,
                        if g.kind == GuideType::CircularRuler { "Radius" } else { "Major Radius" },
                        norm,
                        &lbl,
                        false,
                        LABEL,
                    ) {
                        let rx = 16.0 + v * 784.0;
                        let ry = if g.kind == GuideType::CircularRuler { rx } else { g.radius_y };
                        session.set_guide_radii(rx, ry);
                    }
                }
                GuideType::ArrayRuler | GuideType::PerspectiveArrayRuler => {
                    let norm = ((g.repeat_count.saturating_sub(2)) as f32 / 30.0).clamp(0.0, 1.0);
                    let lbl = format!("{}", g.repeat_count);
                    if let Some(v) =
                        option_slider(ui, pos2(third, third_top), slider_w, "Divisions", norm, &lbl, false, LABEL)
                    {
                        let n = (2.0 + v * 30.0).round() as u32;
                        session.set_guide_repeat_count(n);
                    }
                }
                GuideType::RadialRuler => {
                    let lbl = format!("{}°", g.angle_deg.round() as u32);
                    if let Some(v) = option_slider(
                        ui,
                        pos2(third, third_top),
                        slider_w,
                        "Ray Offset",
                        (g.angle_deg / 360.0).clamp(0.0, 1.0),
                        &lbl,
                        false,
                        LABEL,
                    ) {
                        session.set_guide_angle_deg(v * 360.0);
                    }
                }
                GuideType::Symmetry => {
                    options_button = Rect::from_min_size(pos2(third, third_top + 7.0), vec2(slider_w, 40.0));
                    ui.painter().rect_filled(options_button, 20.0, argb(OPTIONS));
                    text(
                        ui.painter(),
                        options_button.center(),
                        Align2::CENTER_CENTER,
                        "Options",
                        15.0,
                        Weight::Regular,
                        argb(LABEL),
                    );
                    if ui.interact(options_button, ui.scope_id().with("guide options"), Sense::click()).clicked() {
                        self.symmetry_open = !self.symmetry_open;
                    }
                }
                GuideType::Perspective => {}
            }
            // assisted drawing, at the row's end (upright, beside the third)
            let switch_y = third_top + 27.0;
            let right = if wide { rect.right() - 22.0 } else { third + slider_w + gap + slider_w };
            let switch_at = pos2(right - 63.0, switch_y - 14.0);
            crate::transform::switch(ui, switch_at, g.assisted, "assisted");
            let label_at = pos2(if wide { switch_at.x - 12.0 } else { third + slider_w + gap + 8.0 }, switch_y);
            let align = if wide { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            text(ui.painter(), label_at, align, "Assisted Drawing", 15.0, Weight::Regular, argb(LABEL));
            let tap = Rect::from_min_size(switch_at, vec2(63.0, 28.0));
            if ui.interact(tap, ui.scope_id().with("assisted"), Sense::click()).clicked() {
                session.set_guide_assisted(!g.assisted);
            }
        });
        if self.symmetry_open && g.kind == GuideType::Symmetry {
            self.symmetry_options(ctx, look, session, g, options_button);
        }
    }

    /// Symmetry's options over its button: vertical, horizontal, quadrant or radial; kaleidoscope vs
    /// rotational; segment count for radial; assisted.
    fn symmetry_options(
        &mut self,
        ctx: &egui::Context,
        look: &mut Look,
        session: &CanvasSession,
        g: &GuideInfo,
        button: Rect,
    ) {
        let kinds = [SymmetryType::Vertical, SymmetryType::Horizontal, SymmetryType::Quadrant, SymmetryType::Radial];
        let chosen = kinds.iter().position(|k| *k == g.symmetry).unwrap_or(0);
        let radial_extra = if g.symmetry == SymmetryType::Radial { 44.0 } else { 0.0 };
        let height = 44.0 * 4.0 + 3.0 + 14.0 + 40.0 * 2.0 + radial_extra;
        let mut open = true;
        options_menu(ctx, &mut open, button, "Guide Options", height, |ui, inner| {
            let group = Rect::from_min_size(inner.min, vec2(inner.width(), 44.0 * 4.0 + 3.0));
            let labels = ["Vertical", "Horizontal", "Quadrant", "Radial / Kaleidoscope"];
            if let Some(k) = options_choices(ui, look, group, 44.0, &labels, chosen)
                && let Some(kind) = kinds.get(k)
            {
                session.set_guide_symmetry(*kind, g.rotational);
            }
            let rot_label = if g.rotational { "Rotational (turned)" } else { "Kaleidoscope (mirrored)" };
            for (i, (label, on)) in
                [(rot_label, g.rotational), ("Assisted Drawing", g.assisted)].into_iter().enumerate()
            {
                let row = Rect::from_min_size(
                    pos2(inner.left(), group.bottom() + 14.0 + 40.0 * i as f32),
                    vec2(inner.width(), 40.0),
                );
                text(
                    ui.painter(),
                    pos2(row.left() + 6.0, row.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    14.0,
                    Weight::Regular,
                    argb(LABEL),
                );
                crate::transform::switch(ui, pos2(row.right() - 63.0, row.center().y - 14.0), on, label);
                if ui.interact(row, ui.scope_id().with(("symmetry switch", i)), Sense::click()).clicked() {
                    if i == 0 {
                        session.set_guide_symmetry(g.symmetry, !g.rotational);
                    } else {
                        session.set_guide_assisted(!g.assisted);
                    }
                }
            }
            if g.symmetry == SymmetryType::Radial {
                let row =
                    Rect::from_min_size(pos2(inner.left(), group.bottom() + 14.0 + 80.0), vec2(inner.width(), 40.0));
                text(
                    ui.painter(),
                    pos2(row.left() + 6.0, row.center().y),
                    Align2::LEFT_CENTER,
                    &format!("Segments: {}", g.symmetry_segments),
                    14.0,
                    Weight::Regular,
                    argb(LABEL),
                );
                let minus = Rect::from_min_size(pos2(row.right() - 72.0, row.center().y - 14.0), vec2(32.0, 28.0));
                let plus = Rect::from_min_size(pos2(row.right() - 34.0, row.center().y - 14.0), vec2(32.0, 28.0));
                for (r, sym, delta) in [(minus, "−", -2i32), (plus, "+", 2i32)] {
                    ui.painter().rect_filled(r, 8.0, argb(BUTTON));
                    text(ui.painter(), r.center(), Align2::CENTER_CENTER, sym, 16.0, Weight::Bold, argb(LABEL));
                    if ui.interact(r, ui.scope_id().with(("seg step", sym)), Sense::click()).clicked() {
                        let step = if g.rotational { delta / 2 } else { delta };
                        let next = (g.symmetry_segments as i32 + step).clamp(2, 32) as u32;
                        session.set_guide_symmetry_segments(next);
                    }
                }
            }
        });
        if !open {
            self.symmetry_open = false;
        }
    }
}

/// The grid size on its chip at the end of the slider at `at` (`width` wide), as the Android app's
/// slider chip: 12 either side of the words and 3 above and below, 8 right of and 4 above where a
/// plain value sits. Returns whether it was tapped.
fn size_chip(ui: &egui::Ui, at: Pos2, width: f32, label: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), Weight::Regular.font(16.0), argb(CHIP_INK));
    let right = at.x + width - 15.0 + 8.0;
    let top = at.y + 6.0 - 4.0;
    let chip = Rect::from_min_max(pos2(right - galley.size().x - 24.0, top), pos2(right, top + galley.size().y + 6.0));
    ui.painter().rect_filled(chip, 14.0, argb(CHIP));
    ui.painter().galley(pos2(chip.left() + 12.0, chip.top() + 3.0), galley, argb(CHIP_INK));
    ui.interact(chip, ui.scope_id().with("grid size chip"), Sense::click()).clicked()
}

/// The colour bar: its gradient, and a knob where the guide's colour sits.
fn colour_bar(ui: &egui::Ui, rect: Rect, hue: f32) {
    let y = rect.center().y;
    let strip = Rect::from_min_max(pos2(rect.left(), y - 2.75), pos2(rect.right(), y + 2.75));
    let mut mesh = egui::Mesh::default();
    let n = BAR.len() - 1;
    for (i, &c) in BAR.iter().enumerate() {
        let x = strip.left() + strip.width() * i as f32 / n as f32;
        mesh.colored_vertex(pos2(x, strip.top()), argb(c));
        mesh.colored_vertex(pos2(x, strip.bottom()), argb(c));
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let x = (rect.left() + rect.width() * hue.clamp(0.0, 1.0)).clamp(rect.left() + 7.0, rect.right() - 7.0);
    let stop = BAR.get((hue.clamp(0.0, 1.0) * n as f32).round() as usize).copied().unwrap_or(0xFFFFFFFF);
    ui.painter().circle_filled(pos2(x, y), 7.0, Color32::WHITE);
    ui.painter().circle_filled(pos2(x, y), 5.5, argb(stop));
}
