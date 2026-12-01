//! Dropping a colour on the canvas: the colour poured into the area joined to a point whose colour
//! is near the point's own, measured on the reference layer if there is one. While the finger stays
//! down the threshold can change and the pour is redone from the layer as it was; it ends as one
//! undo step. Recolor keeps a pour open while its point moves and its colour changes. A plugin on
//! the fill hook has its say as a pour is let go, on a thread of its own: the pour stays open, its
//! layer held, until it has.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use sumi_engine::document::LayerId;
use sumi_engine::fill::{self, Flood};
use sumi_engine::geom::{IRect, Vec2};
use sumi_engine::selection::Mask;

use crate::hooks::Hooks;
use crate::plugin_run::MOST_FILL;
use crate::reveal::{Reveal, Shake};
use crate::{CanvasSession, Shared, State};

/// Which layer pixels control flood-fill boundaries (`Bucket` / `ColorDrop`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PourSource {
    #[default]
    ActiveOrReference,
    ActiveOnly,
    AllLayers,
}

/// ibisPaint/CSP-style flood-fill area adjustments and sampling source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PourOptions {
    pub expand_px: i8,
    pub close_gap_px: u8,
    pub source: PourSource,
}

/// What is said of a fill with more in it than can go through a plugin.
const TOO_BIG: &str = "This fill is too big for a plugin: it stays as it is.";

/// A pour a plugin is finishing: when it has, and whoever is waiting for that.
#[derive(Default)]
pub(crate) struct Finishing {
    done: Mutex<bool>,
    ended: Condvar,
    /// Set when the pour is dropped while the plugin works: its worker discards instead of
    /// committing the fill.
    cancelled: AtomicBool,
}

impl Finishing {
    /// The pour is being dropped: the worker must not commit it.
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether the worker is to commit the fill (rather than discard it).
    fn keep(&self) -> bool {
        !self.cancelled.load(Ordering::Relaxed)
    }

    fn wait(&self) {
        let mut done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = self.ended.wait(done).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn end(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.ended.notify_all();
    }
}

/// A pour under way.
pub(crate) struct Pour {
    layer: LayerId,
    /// The layer's pixels as the pour began.
    before: Vec<u8>,
    /// Canvas seed pixel last measured from.
    seed: (u32, u32),
    /// The area measured from the point; none while the point is off the canvas.
    flood: Option<Flood>,
    /// The reference layer's pixels when measured on it, so poured over this one.
    elsewhere: Option<Vec<u8>>,
    colour: [f32; 3],
    selection: Option<Mask>,
    alpha_lock: bool,
    /// The threshold last poured, in thousandths, and where the layer was last poured into (x, y,
    /// width, height): outside it the layer is as it was.
    shown: i32,
    shown_region: Option<[u32; 4]>,
    /// What it last poured, as the flood reached (within the selection).
    shown_mask: Option<Mask>,
    /// The flood as a plugin left it, once one has.
    closed: Option<Mask>,
    /// ibisPaint/CSP-style expand, close-gap, and sampling source options.
    options: PourOptions,
    /// Being finished by a plugin: nothing more changes it.
    finishing: Option<Arc<Finishing>>,
}

impl Pour {
    /// The colour poured at `threshold`, as the rectangle of the layer it changes now joined with
    /// the one it changed last (put back as it was where it no longer pours): that rectangle (x, y,
    /// width, height) and its pixels; none if neither changes anything. With `same_flood` (only
    /// the threshold changed since it was shown) only the rectangle where what it pours changed.
    /// Remembered as shown.
    fn pour_region(&mut self, width: u32, threshold: f32, same_flood: bool) -> Option<([u32; 4], Vec<u8>)> {
        let mask = self.flood.as_ref().map(|flood| {
            let mut mask =
                self.closed.clone().unwrap_or_else(|| flood.mask_closed(threshold, self.options.close_gap_px));
            // poured into what is see-through, it goes on under the line it stopped at
            if flood.colour[3] == 0 {
                fill::under_edges(&mut mask, self.elsewhere.as_deref().unwrap_or(&self.before));
            }
            if self.options.expand_px != 0 {
                fill::adjust_mask_area(&mut mask, self.options.expand_px);
            }
            if let Some(sel) = &self.selection {
                for (m, &s) in mask.data.iter_mut().zip(&sel.data) {
                    *m = ((u16::from(*m) * u16::from(s) + 127) / 255) as u8;
                }
            }
            mask
        });
        let now = mask.as_ref().and_then(Mask::bounds);
        // the same colour poured from the same seed colour: the pixels change only where the
        // flood reaches differently (a threshold dragged over a large fill changes its edges)
        let changed = match (&mask, &self.shown_mask) {
            (Some(m), Some(old)) if same_flood && m.data.len() == old.data.len() => Some(differ(m, old)),
            _ => None,
        };
        let region = match (changed, now, self.shown_region) {
            (Some(Some(r)), ..) => r,
            (Some(None), ..) => {
                self.shown_region = now;
                self.shown_mask = mask;
                return None;
            }
            (None, Some(a), Some(b)) => join(a, b),
            (None, a, b) => a.or(b)?,
        };
        self.shown_region = now;
        let [x, y, w, h] = region.map(|v| v as usize);
        let stride = width as usize;
        // the layer as it was there, and what of the flood falls there (a row at a time)
        let cut = |all: &[u8], px: usize| -> Vec<u8> {
            let mut out = Vec::with_capacity(w * h * px);
            for r in y..y + h {
                out.extend_from_slice(all.get((r * stride + x) * px..(r * stride + x + w) * px).unwrap_or(&[]));
            }
            out
        };
        let mut pixels = cut(&self.before, 4);
        if let (Some(mask), Some(flood)) = (&mask, &self.flood) {
            let data = cut(&mask.data, 1);
            let part = Mask { width: region[2], height: region[3], data };
            if self.elsewhere.is_some() {
                fill::pour_over(&mut pixels, &part, self.colour, self.alpha_lock);
            } else {
                fill::pour(&mut pixels, &part, flood.colour, self.colour, self.alpha_lock);
            }
        }
        self.shown_mask = mask;
        Some((region, pixels))
    }

    /// The area measured again from canvas point `seed`, on the reference layer or the layer as
    /// it was.
    fn measure(&mut self, width: u32, height: u32, seed: (u32, u32)) {
        self.seed = seed;
        let sample = self.elsewhere.as_deref().unwrap_or(&self.before);
        self.flood = Flood::new(width, height, sample, seed);
    }

    /// Restores the last preview region back to its pre-pour pixels so composite boundary reads
    /// never include an uncommitted fill preview.
    fn restore_shown(&mut self, width: u32, canvas: Option<&mut sumi_gpu::Canvas>) {
        if let (Some([x, y, w, h]), Some(canvas)) = (self.shown_region.take(), canvas) {
            let (ux, uy, uw, uh, stride) = (x as usize, y as usize, w as usize, h as usize, width as usize);
            let mut out = Vec::with_capacity(uw * uh * 4);
            for r in uy..uy + uh {
                out.extend_from_slice(
                    self.before.get((r * stride + ux) * 4..(r * stride + ux + uw) * 4).unwrap_or(&[]),
                );
            }
            canvas.put_layer_region(self.layer, x, y, w, h, out);
        }
        self.shown_mask = None;
    }

    /// The point moved to `seed`: true if the pour stays as it is, the new point being of the
    /// same colour inside what it poured (the area joined to it then the same), so only the seed
    /// moves; otherwise measured again from it, and false.
    fn moved(&mut self, width: u32, height: u32, seed: (u32, u32)) -> bool {
        let sample = self.elsewhere.as_deref().unwrap_or(&self.before);
        let i = seed.1 as usize * width as usize + seed.0 as usize;
        let colour: Option<[u8; 4]> = sample.get(i * 4..i * 4 + 4).and_then(|c| c.try_into().ok());
        let inside = self.shown_mask.as_ref().and_then(|m| m.data.get(i)).is_some_and(|&v| v > 0);
        if let Some(flood) = self.flood.as_mut()
            && inside
            && colour == Some(flood.colour)
            && flood.reseed(seed)
        {
            self.seed = seed;
            return true;
        }
        self.measure(width, height, seed);
        false
    }

    /// The pour as it now is, put on its layer in `canvas` where it changed (`same_flood`: only
    /// its threshold changed since it was last shown).
    fn show(&mut self, width: u32, canvas: Option<&mut sumi_gpu::Canvas>, same_flood: bool) {
        let threshold = self.shown as f32 / 1000.0;
        let Some(([x, y, w, h], pixels)) = self.pour_region(width, threshold, same_flood) else { return };
        if let Some(canvas) = canvas {
            canvas.put_layer_region(self.layer, x, y, w, h, pixels);
        }
    }
}

/// `mask`, a fill from `seed`, as the plugins on the fill hook leave it: its box goes through with
/// a pixel round it, which, in the picture, is a pixel of no fill, and past the picture's edge
/// nothing. None if they change nothing, or it is too big to go through. Takes a while: nothing
/// is held while it does.
pub(crate) fn closed_by(hooks: &Hooks, mut mask: Mask, seed: (u32, u32)) -> Option<Mask> {
    let [x, y, w, h] = mask.bounds()?;
    let (left, top) = (x.saturating_sub(1), y.saturating_sub(1));
    let (right, bottom) = ((x + w + 1).min(mask.width), (y + h + 1).min(mask.height));
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    if (width * height) as u64 > MOST_FILL {
        hooks.say(TOO_BIG);
        return None;
    }
    let (stride, words) = (mask.width as usize, width.div_ceil(64));
    let mut rows = vec![0_u64; words * height];
    for (from, to) in mask.data.chunks_exact(stride).skip(top as usize).zip(rows.chunks_exact_mut(words)) {
        for (i, &v) in from.iter().skip(left as usize).take(width).enumerate() {
            if let Some(word) = to.get_mut(i / 64).filter(|_| v > 0) {
                *word |= 1 << (i % 64);
            }
        }
    }
    let from = (seed.0.checked_sub(left)? as usize, seed.1.checked_sub(top)? as usize);
    if !hooks.fill_rows(&mut rows, width, height, from) {
        return None;
    }
    for (to, left_of) in mask.data.chunks_exact_mut(stride).skip(top as usize).zip(rows.chunks_exact(words)) {
        for (i, v) in to.iter_mut().skip(left as usize).take(width).enumerate() {
            if left_of.get(i / 64).is_some_and(|word| word >> (i % 64) & 1 == 0) {
                *v = 0;
            }
        }
    }
    Some(mask)
}

/// Ends the open pour: `keep` makes it one undo step, called `name` if given (else "ColorDrop");
/// otherwise (or with nothing poured) the layer goes back to how it was.
fn end_pour(shared: &Shared, st: &mut State, keep: bool, name: Option<&str>) {
    let Some(pour) = st.pour.take() else { return };
    let keep = keep && pour.flood.is_some();
    if let Some(canvas) = st.canvas.as_mut() {
        if keep {
            canvas.name_next_step(name.unwrap_or("ColorDrop"));
        }
        canvas.release_layer(keep, None);
    }
    st.revision += 1;
    shared.frame(st);
}

impl State {
    /// A dropped colour's fill over `region` (x, y, width, height, canvas pixels), the colour
    /// landed on window point `point`, starts spreading in: the canvas as it was is kept to show
    /// over the fill but for a hole that grows. Not with Reduce Motion, nor on a model.
    fn start_reveal(&mut self, point: Vec2, region: [u32; 4]) {
        self.end_reveal();
        if self.reduce_motion || self.scene_shown() || self.sphere.is_some() {
            return;
        }
        let Some(view) = self.view else { return };
        let [x, y, w, h] = region.map(|v| i32::try_from(v).unwrap_or(i32::MAX));
        let rect = IRect::new(x, y, x.saturating_add(w), y.saturating_add(h));
        let mut shake = Shake::from_clock();
        let Some(reveal) = Reveal::new(point, rect, &view, self.window_size, self.display_scale, &mut shake) else {
            return;
        };
        // only what the window shows of it is veiled, at no more pixels than it is shown with
        let (ww, wh) = (self.window_size.0 as f32, self.window_size.1 as f32);
        let seen = [(0.0, 0.0), (ww, 0.0), (0.0, wh), (ww, wh)].map(|(x, y)| view.screen_to_canvas(Vec2::new(x, y)));
        let seen = seen.iter().flatten().fold(None, |b: Option<(Vec2, Vec2)>, &q| {
            let (lo, hi) = b.unwrap_or((q, q));
            Some((Vec2::new(lo.x.min(q.x), lo.y.min(q.y)), Vec2::new(hi.x.max(q.x), hi.y.max(q.y))))
        });
        let Some((lo, hi)) = seen.filter(|(lo, hi)| lo.is_finite() && hi.is_finite()) else { return };
        let seen = IRect::new(
            lo.x.floor() as i32 - 2,
            lo.y.floor() as i32 - 2,
            hi.x.ceil() as i32 + 2,
            hi.y.ceil() as i32 + 2,
        );
        let scale = view.to_screen().scale_factor();
        if let (Some(canvas), Some(gpu)) = (self.canvas.as_mut(), self.gpu.as_ref()) {
            canvas.veil_begin(gpu, rect.intersect(seen), scale);
            if canvas.veil_rect().is_some() {
                self.reveal = Some(reveal);
            }
        }
    }

    /// A fill spreading in shows all of itself now.
    pub(crate) fn end_reveal(&mut self) {
        if self.reveal.take().is_some() {
            if let Some(canvas) = self.canvas.as_mut() {
                canvas.veil_end();
            }
            self.needs_frame = true;
        }
    }
}

/// The smallest rectangle (x, y, width, height) holding every pixel where masks `a` and `b` (of
/// the same size) differ; none where they don't.
fn differ(a: &Mask, b: &Mask) -> Option<[u32; 4]> {
    let w = (a.width as usize).max(1);
    let (mut top, mut bottom, mut left, mut right) = (None, 0, usize::MAX, 0);
    for (y, (p, q)) in a.data.chunks(w).zip(b.data.chunks(w)).enumerate() {
        if p == q {
            continue;
        }
        let Some(first) = p.iter().zip(q).position(|(u, v)| u != v) else { continue };
        let last = p.iter().zip(q).rposition(|(u, v)| u != v).unwrap_or(first);
        top.get_or_insert(y);
        bottom = y;
        left = left.min(first);
        right = right.max(last);
    }
    let top = top?;
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    Some([n(left), n(top), n(right - left + 1), n(bottom - top + 1)])
}

/// The smallest rectangle (x, y, width, height) holding both `a` and `b`.
fn join(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let [ax, ay, aw, ah] = a;
    let [bx, by, bw, bh] = b;
    let (x, y) = (ax.min(bx), ay.min(by));
    [x, y, (ax + aw).max(bx + bw) - x, (ay + ah).max(by + bh) - y]
}

fn thousandths(threshold: f32) -> i32 {
    (threshold.clamp(0.0, 1.0) * 1000.0).round() as i32
}

fn unit(c: f32) -> f32 {
    if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 }
}

/// The canvas pixel under window point (`x`, `y`), if it is on the canvas.
fn seed_at(st: &crate::State, x: f32, y: f32) -> Option<(u32, u32)> {
    st.window_texel(x, y)
}

fn sample_elsewhere(st: &mut State, current: LayerId, source: PourSource) -> Option<Vec<u8>> {
    if st.hooks.as_ref().is_some_and(|hooks| hooks.fill_all_layers()) {
        st.composite_pixels()
    } else {
        match source {
            PourSource::AllLayers => st.composite_pixels(),
            PourSource::ActiveOnly => None,
            PourSource::ActiveOrReference => {
                st.doc.reference().filter(|&r| r != current).and_then(|r| st.layer_pixels(r))
            }
        }
    }
}

impl CanvasSession {
    /// Current flood-fill options (`expand_px`, `close_gap_px`, `source`).
    pub fn pour_options(&self) -> PourOptions {
        self.shared.lock().pour_options
    }

    /// Updates flood-fill options, re-rendering any uncommitted interactive pour immediately.
    pub fn set_pour_options(&self, mut options: PourOptions) {
        options.expand_px = options.expand_px.clamp(-4, 12);
        options.close_gap_px = options.close_gap_px.min(8);
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if st.pour_options == options {
            return;
        }
        st.pour_options = options;
        let (w, h) = (st.doc.width(), st.doc.height());
        let active_open = st
            .pour
            .as_ref()
            .filter(|p| p.finishing.is_none())
            .map(|p| (p.options.source != options.source, p.layer, p.seed));
        if let Some((source_changed, layer, seed)) = active_open {
            let elsewhere = if source_changed {
                if let Some(pour) = st.pour.as_mut() {
                    pour.restore_shown(w, st.canvas.as_mut());
                }
                Some(sample_elsewhere(st, layer, options.source))
            } else {
                None
            };
            if let Some(pour) = st.pour.as_mut().filter(|p| p.finishing.is_none()) {
                pour.options = options;
                if let Some(elsewhere) = elsewhere {
                    pour.elsewhere = elsewhere;
                    pour.measure(w, h, seed);
                }
                pour.show(w, st.canvas.as_mut(), false);
            }
            self.shared.frame(st);
        }
    }

    /// Whether window point (`x`, `y`) is on the artwork, where a dragged colour can come to rest.
    pub fn pour_lands(&self, x: f32, y: f32) -> bool {
        seed_at(&self.shared.lock(), x, y).is_some()
    }

    /// Pours colour (`r`, `g`, `b`, 0..1) at window point (`x`, `y`) with `threshold` (0..1) on
    /// the current layer, within the selection if there is one. False if nothing was poured (off
    /// the canvas, or the layer locked or text). The pour stays open for
    /// [`CanvasSession::pour_threshold`] until [`CanvasSession::pour_end`].
    pub fn pour_begin(&self, x: f32, y: f32, r: f32, g: f32, b: f32, threshold: f32) -> bool {
        self.begin_pour(x, y, [r, g, b], threshold, false)
    }

    /// Pours as [`CanvasSession::pour_begin`] does a colour dragged out and let go, or come to
    /// rest, at window point (`x`, `y`): the fill is made at once, and shows spreading in from the
    /// point over a moment (at once with Reduce Motion).
    pub fn pour_drop(&self, x: f32, y: f32, r: f32, g: f32, b: f32, threshold: f32) -> bool {
        self.begin_pour(x, y, [r, g, b], threshold, true)
    }

    /// The open pour redone from window point (`x`, `y`) instead, from the layer as it was: off
    /// the canvas it pours nothing until it comes back. False if no pour is open.
    pub fn pour_move(&self, x: f32, y: f32) -> bool {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let seed = seed_at(st, x, y);
        let (w, h) = (st.doc.width(), st.doc.height());
        let Some(pour) = st.pour.as_mut().filter(|p| p.finishing.is_none()) else { return false };
        let same = match seed {
            Some(seed) => pour.moved(w, h, seed),
            None => {
                pour.flood = None;
                false
            }
        };
        // moved within what it filled, from the same colour: nothing changes
        if !same {
            pour.show(w, st.canvas.as_mut(), false);
            self.shared.frame(st);
        }
        true
    }

    /// The open pour redone with colour (`r`, `g`, `b`, 0..1).
    pub fn pour_colour(&self, r: f32, g: f32, b: f32) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let Some(pour) = st.pour.as_mut().filter(|p| p.finishing.is_none()) else { return };
        let colour = [r, g, b].map(unit);
        if colour == pour.colour {
            return;
        }
        pour.colour = colour;
        let w = st.doc.width();
        pour.show(w, st.canvas.as_mut(), false);
        self.shared.frame(st);
    }

    /// The open pour redone at `threshold` (0..1).
    pub fn pour_threshold(&self, threshold: f32) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let Some(pour) = st.pour.as_mut().filter(|p| p.finishing.is_none()) else { return };
        let t = thousandths(threshold);
        if t == pour.shown {
            return;
        }
        pour.shown = t;
        let w = st.doc.width();
        pour.show(w, st.canvas.as_mut(), true);
        self.shared.frame(st);
    }

    /// Ends the open pour: `keep` makes it one undo step, called `name` if given (else
    /// "ColorDrop"); otherwise (or with nothing poured) the layer goes back to how it was. Kept,
    /// with a plugin on the fill hook, it ends when that has had its say, on a thread of its own:
    /// [`CanvasSession::pour_finishing`] until then.
    pub fn pour_end(&self, keep: bool, name: Option<String>) {
        if !keep {
            // a plugin may still be finishing this pour: tell it to discard before waiting for it,
            // or the worker would commit the fill and this cancel would have nothing left to end.
            // flag it under the lock the worker reads it under, so it cannot miss the cancel
            let guard = self.shared.lock();
            if let Some(finishing) = guard.pour.as_ref().and_then(|pour| pour.finishing.clone()) {
                finishing.cancel();
            }
            drop(guard);
        }
        self.await_pour();
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if keep && self.finish_pour(st, &name) {
            return;
        }
        end_pour(&self.shared, st, keep, name.as_deref());
    }

    /// Surrounding Fill / Surrounding Erase (ibisPaint enclosure fill): takes a polygon in window
    /// pixels, analyses lineart strictly inside the polygon's bounding box (honouring
    /// `pour_options`: `close_gap_px`, `expand_px`, `source`), and fills or erases only closed
    /// interior regions bounded by lineart inside the enclosure as one atomic undo step.
    pub fn surrounding_paint(&self, window_points: &[(f32, f32)], erase: bool, threshold: f32) -> bool {
        let canvas_pts: Vec<(f32, f32)> = {
            let st = self.shared.lock();
            let Some(view) = st.view else { return false };
            window_points
                .iter()
                .filter_map(|&(x, y)| view.screen_to_canvas(Vec2::new(x, y)).filter(|p| p.is_finite()))
                .map(|p| (p.x, p.y))
                .collect()
        };
        self.surrounding_paint_canvas(&canvas_pts, erase, threshold)
    }

    /// Like [`CanvasSession::surrounding_paint`], taking enclosure points already in canvas pixels.
    pub(crate) fn surrounding_paint_canvas(&self, canvas_points: &[(f32, f32)], erase: bool, threshold: f32) -> bool {
        self.pour_end(true, None);
        self.await_pour();
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        let current = st.doc.current();
        let Some(layer) = st.doc.layer(current).cloned() else { return false };
        if st.doc.is_locked(current) || layer.drawn_from_data() {
            return false;
        }
        let canvas_pts: Vec<Vec2> =
            canvas_points.iter().map(|&(x, y)| Vec2::new(x, y)).filter(|p| p.is_finite()).collect();
        if canvas_pts.len() < 3 {
            return false;
        }
        let (w, h) = (st.doc.width(), st.doc.height());
        let Some(before) = st.current_pixels() else { return false };
        let elsewhere = sample_elsewhere(st, current, st.pour_options.source);
        let sample = elsewhere.as_deref().unwrap_or(&before);
        let include_solid_islands = erase && elsewhere.is_none();
        let Some(mut patch) = fill::surrounding_mask_with_islands(
            w,
            h,
            sample,
            &canvas_pts,
            threshold,
            st.pour_options.close_gap_px,
            st.pour_options.expand_px,
            include_solid_islands,
        ) else {
            return false;
        };
        if let Some(sel) = st.reach_selection() {
            let pw = patch.rect.width() as usize;
            let ph = patch.rect.height() as usize;
            let sw = w as usize;
            for py in 0..ph {
                let sy = patch.rect.y0 as usize + py;
                for px in 0..pw {
                    let sx = patch.rect.x0 as usize + px;
                    let s = sel.data.get(sy * sw + sx).copied().unwrap_or(0);
                    if let Some(v) = patch.coverage.get_mut(py * pw + px) {
                        *v = ((u16::from(*v) * u16::from(s) + 127) / 255) as u8;
                    }
                }
            }
            patch = match patch.trim() {
                Some(p) => p,
                None => return false,
            };
        }
        let rect = patch.rect;
        let (rw, rh) = (rect.width() as usize, rect.height() as usize);
        let stride = w as usize;
        let mut pixels = Vec::with_capacity(rw * rh * 4);
        for ry in 0..rh {
            let sy = rect.y0 as usize + ry;
            let sx = rect.x0 as usize;
            pixels.extend_from_slice(before.get((sy * stride + sx) * 4..(sy * stride + sx + rw) * 4).unwrap_or(&[]));
        }
        let mask = Mask { width: rect.width(), height: rect.height(), data: patch.coverage };
        if erase {
            let alpha_lock = layer.alpha_lock;
            if !alpha_lock {
                for (px, &m) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(&mask.data) {
                    if m == 0 {
                        continue;
                    }
                    let keep = 255u16.saturating_sub(u16::from(m));
                    for c in px.iter_mut() {
                        *c = ((u16::from(*c) * keep + 127) / 255) as u8;
                    }
                }
            }
        } else {
            let colour = st.color.map(unit);
            fill::pour_over(&mut pixels, &mask, colour, layer.alpha_lock);
        }
        if let Some(canvas) = st.canvas.as_mut() {
            canvas.name_next_step(if erase { "Surrounding Erase" } else { "Surrounding Fill" });
            canvas.write_layer_part(current, rect, pixels);
            st.flush();
            st.revision += 1;
            self.shared.frame(st);
            return true;
        }
        false
    }

    /// Whether a fill let go is still being finished by a plugin: nothing should be started until
    /// it is. The pour's own calls wait for it.
    pub fn pour_finishing(&self) -> bool {
        self.shared.lock().pour.as_ref().is_some_and(|pour| pour.finishing.is_some())
    }
}

impl CanvasSession {
    /// Pours `colour` at window point (`x`, `y`) with `threshold` (see
    /// [`CanvasSession::pour_begin`]); `spread`: shown spreading in from the point.
    fn begin_pour(&self, x: f32, y: f32, colour: [f32; 3], threshold: f32, spread: bool) -> bool {
        self.pour_end(true, None);
        self.await_pour();
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        // a fill still spreading in shows all of itself
        st.end_reveal();
        let [r, g, b] = colour;
        let Some(seed) = seed_at(st, x, y) else { return false };
        let (w, h) = (st.doc.width(), st.doc.height());
        let current = st.doc.current();
        let Some(layer) = st.doc.layer(current).cloned() else { return false };
        // a plugin's layer that takes a dropped colour makes of it what it will, as one step
        if layer.plugin.is_some() && !st.doc.is_locked(current) && st.plugin_layer_fills(current) {
            let at = Vec2::new(seed.0 as f32 + 0.5, seed.1 as f32 + 0.5);
            let done = st.fill_plugin_layer(current, at, [r, g, b], threshold);
            if done {
                self.shared.frame(st);
            }
            return done;
        }
        if st.doc.is_locked(current) || layer.drawn_from_data() {
            return false;
        }
        let Some(before) = st.current_pixels() else { return false };
        let within = st.reach_selection();
        // measured on every layer seen while a plugin says so, else per user source preference.
        let elsewhere = sample_elsewhere(st, current, st.pour_options.source);
        let mut pour = Pour {
            layer: current,
            before,
            seed,
            flood: None,
            elsewhere,
            colour: [r, g, b].map(unit),
            selection: within,
            alpha_lock: layer.alpha_lock,
            shown: thousandths(threshold),
            shown_region: None,
            shown_mask: None,
            closed: None,
            options: st.pour_options,
            finishing: None,
        };
        pour.measure(w, h, seed);
        if pour.flood.is_none() {
            return false;
        }
        if let Some(canvas) = st.canvas.as_mut() {
            canvas.hold_layer(current);
        }
        pour.show(w, st.canvas.as_mut(), false);
        let region = pour.shown_region;
        st.pour = Some(pour);
        if let Some(region) = region.filter(|_| spread) {
            st.start_reveal(Vec2::new(x, y), region);
        }
        self.shared.frame(st);
        true
    }

    /// Waits for a fill a plugin is finishing, if there is one.
    pub(crate) fn await_pour(&self) {
        let finishing = self.shared.lock().pour.as_ref().and_then(|pour| pour.finishing.clone());
        if let Some(finishing) = finishing {
            finishing.wait();
        }
    }

    /// Hands the open pour to a thread of its own, to end when the plugins on the fill hook have
    /// had their say; false if none wants to, and it is to end now.
    fn finish_pour(&self, st: &mut State, name: &Option<String>) -> bool {
        let Some(hooks) = st.hooks.clone().filter(|hooks| hooks.fill_mask()) else { return false };
        let Some(pour) = st.pour.as_mut() else { return false };
        let threshold = pour.shown as f32 / 1000.0;
        let Some(flood) = pour.flood.as_ref() else { return false };
        let (mask, seed) = (flood.mask_closed(threshold, pour.options.close_gap_px), flood.seed());
        let finishing = Arc::new(Finishing::default());
        let (shared, ended, name) = (Arc::clone(&self.shared), Arc::clone(&finishing), name.clone());
        let work = move || {
            let closed = if ended.keep() { closed_by(&hooks, mask, seed) } else { None };
            let mut guard = shared.lock();
            let st = &mut *guard;
            // read the decision under the lock: a cancel needs it too, so what it says here is final
            let keep = ended.keep();
            if keep {
                let width = st.doc.width();
                if let (Some(pour), Some(closed)) = (st.pour.as_mut(), closed) {
                    pour.closed = Some(closed);
                    pour.show(width, st.canvas.as_mut(), false);
                }
            }
            end_pour(&shared, st, keep, name.as_deref());
            drop(guard);
            ended.end();
        };
        if std::thread::Builder::new().name("fill".to_owned()).spawn(work).is_err() {
            return false;
        }
        pour.finishing = Some(finishing);
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A mask filled all over.
    pub(crate) fn mask_of_box(width: u32, height: u32) -> Mask {
        Mask { width, height, data: vec![255; width as usize * height as usize] }
    }

    #[test]
    fn dropping_a_pour_tells_a_finishing_plugin_to_discard_it() {
        let s = CanvasSession::new(100, 100);
        let finishing = Arc::new(Finishing::default());
        {
            let mut st = s.shared.lock();
            st.pour = Some(Pour {
                layer: LayerId(1),
                before: Vec::new(),
                seed: (0, 0),
                flood: None,
                elsewhere: None,
                colour: [0.0; 3],
                selection: None,
                alpha_lock: false,
                shown: 0,
                shown_region: None,
                shown_mask: None,
                closed: None,
                options: PourOptions::default(),
                finishing: Some(Arc::clone(&finishing)),
            });
        }
        // already ended, so the wait returns at once; the flag is set before the wait either way
        finishing.end();
        assert!(finishing.keep());
        s.pour_end(false, None);
        assert!(!finishing.keep(), "a dropped pour must tell its worker not to commit the fill");
        assert!(s.shared.lock().pour.is_none());
    }

    #[test]
    fn set_pour_options_all_layers_close_gap_and_expand_fill_cleanly() {
        let Some(s) = crate::tests::session(32, 32) else { return };
        let fill_layer = s.shared.lock().doc.current();
        let line_id = s.add_layer();
        let mut px = vec![0u8; 32 * 32 * 4];
        for x in 0..32u32 {
            if !(15..=16).contains(&x) {
                let i = ((16 * 32 + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        if let Some(canvas) = s.shared.lock().canvas.as_mut() {
            canvas.put_layer_region(LayerId(line_id), 0, 0, 32, 32, px);
        }
        assert!(s.select_layer(fill_layer.0));
        s.set_pour_options(PourOptions { expand_px: 1, close_gap_px: 2, source: PourSource::AllLayers });
        assert_eq!(s.pour_options().close_gap_px, 2);
        assert!(s.pour_begin(4.0, 4.0, 1.0, 0.2, 0.2, 0.4));
        s.pour_end(true, Some("Bucket".to_owned()));
        let out_px = s.shared.lock().layer_pixels(fill_layer).unwrap();
        // Top half filled, bottom half below gapped wall kept transparent.
        assert_eq!(out_px[(4 * 32 + 4) * 4 + 3], 255);
        assert_eq!(out_px[(4 * 32 + 4) * 4], 255);
        assert!(out_px[(4 * 32 + 4) * 4 + 1] < 100);
        assert_eq!(&out_px[(24 * 32 + 4) * 4..(24 * 32 + 4) * 4 + 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn switching_source_on_open_pour_remeasures_clean_boundaries() {
        let Some(s) = crate::tests::session(32, 32) else { return };
        let fill_layer = s.shared.lock().doc.current();
        let line_id = s.add_layer();
        let mut px = vec![0u8; 32 * 32 * 4];
        for x in 0..32u32 {
            let i = ((16 * 32 + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
        if let Some(canvas) = s.shared.lock().canvas.as_mut() {
            canvas.put_layer_region(LayerId(line_id), 0, 0, 32, 32, px);
        }
        assert!(s.select_layer(fill_layer.0));
        s.set_pour_options(PourOptions { expand_px: 0, close_gap_px: 0, source: PourSource::ActiveOnly });
        assert!(s.pour_begin(4.0, 4.0, 1.0, 0.1, 0.1, 0.4));
        // Switch boundary source while the pour is still open: should re-measure across all layers
        // and retract the fill from below the wall.
        s.set_pour_options(PourOptions { expand_px: 0, close_gap_px: 0, source: PourSource::AllLayers });
        s.pour_end(true, Some("Bucket".to_owned()));
        let out_px = s.shared.lock().layer_pixels(fill_layer).unwrap();
        assert_eq!(out_px[(4 * 32 + 4) * 4 + 3], 255);
        assert_eq!(&out_px[(24 * 32 + 4) * 4..(24 * 32 + 4) * 4 + 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn a_fill_goes_through_a_row_of_bits_and_comes_back_by_where_it_was() {
        use crate::plugin_run::tests::{FILL_AT, fill_module};
        use crate::plugin_run::{Hook, Running};
        // takes out the fifth pixel of every row it is handed
        let out = "(i64.store (i32.const 65536) (i64.const 16))";
        let hooks = Hooks::default();
        let module = fill_module(FILL_AT, "(i32.const 1)", out);
        hooks.put_on("fill".to_owned(), Running::start(&module, &[]).unwrap(), &[Hook::FillMask]);
        // a block of 10 x 3 at (20, 5) in a mask of 100 x 50, with soft values
        let mut mask = Mask { width: 100, height: 50, data: vec![0; 100 * 50] };
        for y in 5..8 {
            mask.data[y * 100 + 20..y * 100 + 30].fill(90);
        }
        let closed = closed_by(&hooks, mask.clone(), (22, 6)).unwrap();
        // its box and a pixel round it start at (19, 4): the fifth pixel is at 23
        for y in 5..8 {
            assert_eq!(closed.data[y * 100 + 23], 0, "{y}");
            assert_eq!(closed.data[y * 100 + 22], 90, "what stays keeps its value");
            assert_eq!(closed.data[y * 100 + 24], 90);
        }
        assert_eq!(closed.data.iter().filter(|&&v| v > 0).count(), 27);
    }

    #[test]
    fn a_box_at_the_picture_s_edge_has_nothing_past_it() {
        use crate::plugin_run::tests::fill_module;
        use crate::plugin_run::{Hook, Running};
        // it must be told 3 wide and 2 tall (nothing left or above, a pixel right and below) and
        // the seed at (1, 0), or it crashes
        let begin = "(if (i32.or (i32.ne (local.get 0) (i32.const 3)) (i32.or (i32.ne (local.get 1) (i32.const 2))
                (i32.or (i32.ne (local.get 2) (i32.const 1)) (i32.ne (local.get 3) (i32.const 0)))))
                (then (unreachable)))
             (i32.const 65536)";
        let hooks = Hooks::default();
        let module = fill_module(begin, "(i32.const 0)", "");
        hooks.put_on("fill".to_owned(), Running::start(&module, &[]).unwrap(), &[Hook::FillMask]);
        let mut mask = Mask { width: 100, height: 50, data: vec![0; 100 * 50] };
        mask.data[0..2].fill(255);
        assert!(closed_by(&hooks, mask, (1, 0)).is_none());
        assert_eq!(hooks.take_said(), None);
    }

    #[test]
    fn surrounding_fill_erase_and_global_color_range_work_end_to_end() {
        let Some(s) = crate::tests::session(64, 64) else { return };
        let layer_id = s.shared.lock().doc.current();
        // Draw two separate black rectangular rings: [8..26, 8..26] and [38..56, 8..26].
        let mut rgba = vec![0u8; 64 * 64 * 4];
        for (x0, x1) in [(8usize, 26usize), (38usize, 56usize)] {
            for y in 8..=26 {
                for x in x0..=x1 {
                    if x == x0 || x == x1 || y == 8 || y == 26 {
                        let i = (y * 64 + x) * 4;
                        rgba[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
                    }
                }
            }
        }
        if let Some(canvas) = s.shared.lock().canvas.as_mut() {
            canvas.put_layer_region(layer_id, 0, 0, 64, 64, rgba);
        }
        s.set_color(0.0, 0.8, 0.2);

        // Enclose BOTH rings with Surrounding Fill via touch/lasso gesture.
        let enclosure = vec![(4.0, 4.0), (60.0, 4.0), (60.0, 32.0), (4.0, 32.0)];
        assert!(s.surrounding_paint(&enclosure, false, 0.15));
        let filled = s.shared.lock().layer_pixels(layer_id).unwrap();
        // Interiors of both closed rings must be filled green; exterior stays transparent.
        assert!(filled[(17 * 64 + 17) * 4 + 3] > 200, "left ring interior filled");
        assert!(filled[(17 * 64 + 47) * 4 + 3] > 200, "right ring interior filled");
        assert_eq!(filled[(2 * 64 + 2) * 4 + 3], 0, "exterior outside rings untouched");
        assert_eq!(filled[(17 * 64 + 32) * 4 + 3], 0, "gap between rings untouched");

        // Magic Wand contiguous vs global color range:
        // Clicking inside left green island in contiguous mode selects ONLY left island;
        // switching to global (`contiguous = false`) selects BOTH disconnected green islands.
        s.select_by_colour_mode(17.0, 17.0, 0.15, crate::SelectionJoin::Add, false, true);
        let cont_count = {
            let st = s.shared.lock();
            st.selection.as_ref().expect("sel").data.iter().filter(|&&v| v > 127).count()
        };
        s.select_none();
        s.select_by_colour_mode(17.0, 17.0, 0.15, crate::SelectionJoin::Add, false, false);
        let glob_count = {
            let st = s.shared.lock();
            st.selection.as_ref().expect("sel").data.iter().filter(|&&v| v > 127).count()
        };
        assert!(
            glob_count > cont_count + 100,
            "global selection ({glob_count}) must include both islands vs contiguous ({cont_count})"
        );

        // Surrounding Erase removes both filled interiors in one atomic undo step.
        s.select_none();
        assert!(s.surrounding_paint(&enclosure, true, 0.15));
        let erased = s.shared.lock().layer_pixels(layer_id).unwrap();
        assert_eq!(erased[(17 * 64 + 17) * 4 + 3], 0, "left interior erased");
        assert_eq!(erased[(17 * 64 + 47) * 4 + 3], 0, "right interior erased");
        assert!(s.undo().is_some());
        let restored = s.shared.lock().layer_pixels(layer_id).unwrap();
        assert!(restored[(17 * 64 + 17) * 4 + 3] > 200, "undo restores surrounding erase");
    }
}
