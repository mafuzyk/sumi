//! Sumi on the desktop: the engine draws the canvas into the window, and the interface is
//! drawn over it with egui, on the same device.

// no console window behind the app on Windows (a debug build keeps it, for the log)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod adjust_panels;
mod adjustments;
mod alert;
mod animated_export;
mod animation;
mod autosave;
mod canvas_info;
mod chrome;
mod colour_drop;
mod colours;
mod comic;
mod compact_colours;
mod companion;
mod copy_paste;
mod crop;
mod curve;
mod custom_canvas;
mod export_card;
mod file_chooser;
mod files;
#[cfg(target_os = "macos")]
mod finder;
mod gallery;
mod gallery_file_picker;
mod gesture_controls;
mod gradient_map;
mod guide_editor;
mod icons;
mod input;
mod layer_choice;
mod layers;
mod library;
mod licences;
mod lighting;
mod liquify;
mod look;
mod menu;
mod model_picture;
mod navigator;
mod overlays;
mod panel;
mod pdf;
mod pen;
mod prefs;
mod projection;
mod quick_menu;
mod recolor;
mod reference;
mod screen;
mod selection;
mod settings;
mod shape_tool;
mod shortcuts;
mod sound;
mod source_editor;
mod startup;
mod stroke_sound;
mod studio;
mod system_clipboard;
mod text;
mod timelapse;
mod tool_header;
mod tool_rail;
mod touch_keyboard;
mod transform;
mod transform_numeric;
mod ui;
mod video;
mod zoom;

use std::sync::Arc;
use std::time::{Duration, Instant};

use sumi_core::CanvasSession;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::screen::Screen;
use crate::ui::{Action, Interface};

/// A new artwork's size when the screen's isn't known.
const FALLBACK_CANVAS: (u32, u32) = (1920, 1080);

/// A picture being made a new artwork: since when, the gallery folder it goes in, and its reading.
type ReadingPhoto = (Instant, Option<String>, std::thread::JoinHandle<Result<Arc<CanvasSession>, String>>);

enum DestinationAction {
    SaveAs,
    Export(files::Format, u8),
    PluginExport(String),
    Share(Vec<sumi_core::GalleryArtwork>, files::Format, u8),
}

struct AwaitingDestination {
    response: Option<file_chooser::Response>,
    action: DestinationAction,
    /// Export must not silently switch to another artwork while a chooser is open.
    source: Option<Arc<CanvasSession>>,
}

/// An artwork in the gallery being opened: since when, its folder, the moving format it is
/// opened to be shared as (the gallery's Share), and its reading.
type ReadingArtwork =
    (Instant, String, Option<animated_export::Animated>, std::thread::JoinHandle<Result<Arc<CanvasSession>, String>>);

/// Artworks being brought in into a gallery folder: one read on a thread of its own (an artwork of
/// many layers takes seconds), since when, optional crash-recovery ID to clean up once saved, and
/// those still to come.
struct Importing {
    since: Instant,
    stage: ImportStage,
    folder: Option<String>,
    recovery_id: Option<u64>,
    rest: std::collections::VecDeque<(Vec<std::path::PathBuf>, Option<u64>)>,
}

/// An artwork coming in: read, then (a package's) its time-lapse taken into its new folder, both
/// off the window's thread (a long time-lapse is hundreds of videos, every frame decoded).
enum ImportStage {
    Reading(std::thread::JoinHandle<Option<(Arc<CanvasSession>, Option<std::path::PathBuf>)>>),
    TakingTimeLapse(std::thread::JoinHandle<()>, Arc<CanvasSession>, String),
}

impl ImportStage {
    fn is_finished(&self) -> bool {
        match self {
            ImportStage::Reading(t) => t.is_finished(),
            ImportStage::TakingTimeLapse(t, ..) => t.is_finished(),
        }
    }
}

impl Importing {
    /// The first of `artworks` (each its files and optional recovery ID) read on its own thread,
    /// into `folder`; none left, none.
    fn next(
        mut artworks: std::collections::VecDeque<(Vec<std::path::PathBuf>, Option<u64>)>,
        folder: Option<String>,
    ) -> Option<Importing> {
        let (paths, recovery_id) = artworks.pop_front()?;
        let reading = std::thread::spawn(move || files::open_artwork_files(paths));
        Some(Importing {
            since: Instant::now(),
            stage: ImportStage::Reading(reading),
            folder,
            recovery_id,
            rest: artworks,
        })
    }

    /// Putting a batch back after the artwork in hand could not be opened (leaving the one on
    /// screen failed): the next waits to be read so the queue is not lost.
    #[cfg(test)]
    fn after_failed_open(
        rest: std::collections::VecDeque<(Vec<std::path::PathBuf>, Option<u64>)>,
        folder: Option<String>,
    ) -> Option<Importing> {
        Importing::next(rest, folder)
    }
}

/// What the layers' textures may take on the GPU, bytes: past it, the layers not worked on are kept
/// compressed in memory until needed.
const LAYERS_ON_GPU: u64 = 2 << 30;

/// The computer's memory, bytes; none if the system doesn't say.
#[cfg(windows)]
#[allow(unsafe_code)]
fn memory_total() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set, as the call asks
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys).filter(|&b| b > 0)
}

/// The computer's memory, bytes; none if the system doesn't say.
#[cfg(target_os = "macos")]
fn memory_total() -> Option<u64> {
    Some(objc2_foundation::NSProcessInfo::processInfo().physicalMemory()).filter(|&b| b > 0)
}

/// The computer's memory, bytes; none if the system doesn't say.
#[cfg(not(any(windows, target_os = "macos")))]
fn memory_total() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = meminfo.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024).filter(|&b| b > 0)
}

/// How long an artwork opens before it says so, as the tablet's.
const SLOW_OPENING: Duration = Duration::from_millis(500);

/// A window event (a frame among them) that takes longer than this is logged: the window waits on
/// it.
const SLOW_EVENT: Duration = Duration::from_millis(100);

/// Logs, once dropped, a window event that took longer than [`SLOW_EVENT`] (a dialog it waited on
/// counts too): what holds the window up shows in the log.
struct Timed(&'static str, Instant);

impl Drop for Timed {
    fn drop(&mut self) {
        let took = self.1.elapsed();
        if took > SLOW_EVENT {
            log::warn!("{} took {} ms", self.0, took.as_millis());
        }
    }
}
/// The veil over the window while it does.
const OPENING_VEIL: u32 = 0x66000000;

/// Over the window while a slow artwork opens: veiled, saying so (and taking the presses).
fn opening_veil(ctx: &egui::Context) {
    veil(ctx, "Opening…");
}

/// Over the window while something slow is under way: veiled, saying `what` (and taking the
/// presses).
fn veil(ctx: &egui::Context, what: &str) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("opening")).fixed_pos(screen.min).order(egui::Order::Foreground).show(ctx, |ui| {
        ui.allocate_rect(screen, egui::Sense::click_and_drag());
        ui.painter().rect_filled(screen, 0, look::argb(OPENING_VEIL));
        let ink = look::argb(look::pc::TEXT);
        look::text(ui.painter(), screen.center(), egui::Align2::CENTER_CENTER, what, 17.0, look::Weight::Regular, ink);
    });
}

/// How long the canvases' pipelines are made before the window says so (on a slow GPU's shader
/// compiler they take a minute or more, and a canvas opened meanwhile waits for them).
const CANVASES_SLOW: Duration = Duration::from_secs(2);
/// What the window says meanwhile.
const GETTING_READY: &str = "Getting the canvas ready…";

/// What a canvas's veil says while it opens: while the pipelines it waits for are still being
/// made (`waiting`), that.
fn opening_words(waiting: bool) -> &'static str {
    if waiting { GETTING_READY } else { "Opening…" }
}

/// At the gallery's foot while the canvases' pipelines are still being made: a note saying so,
/// over the gallery, which takes its presses as ever.
fn getting_ready_note(ctx: &egui::Context) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("getting ready")));
    let ink = look::argb(look::pc::TEXT);
    let wide = painter.layout_no_wrap(GETTING_READY.to_owned(), look::Weight::Regular.font(15.0), ink).size().x;
    let note = egui::Rect::from_center_size(
        egui::pos2(screen.center().x, screen.bottom() - 24.0 - 18.0),
        egui::vec2(wide + 36.0, 36.0),
    );
    painter.rect_filled(note, 18.0, look::argb(look::pc::BAR));
    look::text(&painter, note.center(), egui::Align2::CENTER_CENTER, GETTING_READY, 15.0, look::Weight::Regular, ink);
}

fn main() {
    // the folder the app kept before it was named Sumi, moved once before anything opens it
    files::migrate_app_dir();
    // the log, to the app folder's file too, and a crash's message into it
    startup::init();
    // the layers may take half the computer's memory, as on the tablet (so how many a canvas holds
    // grows with it), their textures up to 2 GiB of it; the composite is made around the layers
    // not being worked on, so a frame composites only those
    if let Some(total) = memory_total() {
        sumi_core::set_layer_budget(total / 2);
    }
    sumi_core::set_resident_budget(LAYERS_ON_GPU);
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            startup::stopped(&format!("it couldn't make its window's event loop: {e}"));
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    // a Mac hands the files opened from the Finder to the app as it runs, not in its arguments
    #[cfg(target_os = "macos")]
    finder::watch();
    // the colour profiles imported before
    sumi_core::set_profile_folder(files::app_dir().join("profiles").to_string_lossy().into_owned());
    let mut gallery = gallery::Gallery::new();
    gallery.refresh_recoveries(&[]);
    let mut app = App {
        wake: event_loop.create_proxy(),
        started: Instant::now(),
        last_frame: Instant::now(),
        again: None,
        finishing_since: None,
        stroke_sound: stroke_sound::StrokeSound::default(),
        opening: None,
        importing: None,
        reading_artwork: None,
        share_once_made: None,
        reading_photo: None,
        file_picker: None,
        destination: None,
        screen: None,
        tabs: Vec::new(),
        active_tab: None,
        recovery_write: None,
        session: None,
        artwork: None,
        gallery,
        ui: Interface::default(),
        input: input::Input::default(),
        title: String::new(),
        zoom: None,
        projection: None,
        displays_seen: None,
        // files the app was opened with ("Open with", or dropped on its icon) come in as a drop on
        // the gallery does
        dropped: std::env::args_os().skip(1).map(std::path::PathBuf::from).filter(|p| p.is_file()).collect(),
        tap_held: None,
        interface_touches: input::InterfaceTouches::default(),
        closed: false,
    };
    // a panic on the window's thread ends the app: said, rather than the window just vanishing
    // (its message and place are in the log already)
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| event_loop.run_app(&mut app))) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => startup::stopped(&format!("its window's event loop stopped: {e}")),
        Err(panic) => {
            if let Some(screen) = &app.screen {
                screen.window.set_visible(false);
            }
            startup::stopped(sumi_gpu::panic_message(panic.as_ref()));
            // what the app held is let go by the system: a driver that panicked may not take it back
            std::process::exit(101);
        }
    }
}

struct OpenTab {
    id: u64,
    session: Arc<CanvasSession>,
    artwork_dir: String,
    path: Option<std::path::PathBuf>,
    saved_edits: u64,
    last_recovery_edits: u64,
    last_recovery_at: Instant,
    has_recovery: bool,
}

impl OpenTab {
    fn is_saved(&self, edits: u64) -> bool {
        edits == self.saved_edits || (self.path.is_none() && self.session.edits_saved() == Some(edits))
    }
}

struct App {
    /// Wakes the loop from other threads (the pen's, on Wayland).
    wake: winit::event_loop::EventLoopProxy<()>,
    started: Instant,
    /// When the last frame was drawn, and when another is wanted (the canvas or the interface still
    /// moving, or a hold to be timed).
    last_frame: Instant,
    again: Option<Instant>,
    /// Since when a plugin has been finishing a fill.
    finishing_since: Option<Instant>,
    /// The strokes' sound, played while a plugin makes it.
    stroke_sound: stroke_sound::StrokeSound,
    /// An artwork's canvas being made on a thread of its own as it opens, and since when.
    opening: Option<(Instant, std::thread::JoinHandle<()>)>,
    /// Artworks being brought in, read on a thread of their own one after another.
    importing: Option<Importing>,
    /// An artwork in the gallery being opened, read on a thread of its own (an artwork of many
    /// layers holds hundreds of MB): since when, its folder, and the reading.
    reading_artwork: Option<ReadingArtwork>,
    /// The gallery's animated Share of the artwork just opened, started once its canvas is made
    /// (the preview's frames and the file are read from it).
    share_once_made: Option<animated_export::Animated>,
    /// A picture made a new artwork (the gallery's Photo), read on a thread of its own: since
    /// when, the gallery folder it goes in, and the reading.
    reading_photo: Option<ReadingPhoto>,
    /// Linux gallery file chooser: stays in our own window when no portal or external dialog is
    /// installed. Windows and macOS continue using their native file dialogs.
    file_picker: Option<(gallery_file_picker::Picker, Option<String>)>,
    /// Nonblocking Linux Save/Export/Share destination selector.
    destination: Option<AwaitingDestination>,
    screen: Option<Screen>,
    /// Open document tabs kept alive in memory, and index of the currently active tab.
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    /// Active background crash-recovery snapshot write: `(tab_id, edits, thread)`.
    recovery_write: Option<(u64, u64, std::thread::JoinHandle<std::io::Result<std::path::PathBuf>>)>,
    /// The artwork open and its folder in the gallery; none while the gallery shows.
    session: Option<Arc<CanvasSession>>,
    artwork: Option<String>,
    gallery: gallery::Gallery,
    ui: Interface,
    input: input::Input,
    /// The window's title as last set.
    title: String,
    /// The gallery zooming into the artwork opening, or out of the one closing.
    zoom: Option<zoom::Zoom>,
    /// Project canvas's window on a second display, and when the displays were last looked at.
    projection: Option<projection::Projection>,
    displays_seen: Option<Instant>,
    /// Files dropped on the window (or the app opened with), taken in together at the next frame
    /// (a model with its material file and images comes in one drop).
    dropped: Vec<std::path::PathBuf>,
    /// Tap Assistance: a lone finger's touch, where it landed and when, while it is held there.
    tap_held: Option<(u64, winit::dpi::PhysicalPosition<f64>, Instant)>,
    /// Which touch the interface follows: a finger on it beside a hand resting on the canvas.
    interface_touches: input::InterfaceTouches,
    /// The window was closed (the artwork open kept): the app's end needs nothing more.
    closed: bool,
}

/// Renders the Sumi window icon (256×256 RGBA) from the enso brush mark over an opaque white
/// rounded tile with transparent outer corners, keeping it crisp on both dark and light taskbars.
fn window_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    const SIDE: u32 = 256;
    const RADIUS: f32 = 56.0;
    const MARK_SIDE: u32 = 208;
    let mark = image::load_from_memory(include_bytes!("start_mark.png")).ok()?.into_rgba8();
    let resized = image::imageops::resize(&mark, MARK_SIDE, MARK_SIDE, image::imageops::FilterType::Lanczos3);
    let mut tile = image::RgbaImage::new(SIDE, SIDE);
    let half = SIDE as f32 / 2.0;
    let inner = half - RADIUS;
    for (x, y, px) in tile.enumerate_pixels_mut() {
        let dx = (x as f32 + 0.5 - half).abs() - inner;
        let dy = (y as f32 + 0.5 - half).abs() - inner;
        let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - RADIUS;
        let alpha = (0.5 - dist).clamp(0.0, 1.0);
        if alpha > 0.0 {
            let a = (alpha * 255.0).round() as u8;
            *px = image::Rgba([255, 255, 255, a]);
        }
    }
    let pad = i64::from((SIDE - MARK_SIDE) / 2);
    image::imageops::overlay(&mut tile, &resized, pad, pad);
    Some((SIDE, SIDE, tile.into_raw()))
}

/// The app's icon, for the window's title bar and the task bar.
fn window_icon() -> Option<winit::window::Icon> {
    let (width, height, rgba) = window_icon_rgba()?;
    winit::window::Icon::from_rgba(rgba, width, height).ok()
}

/// Tap Assistance holds a finger's touch where it landed this long.
const TAP_HOLD: std::time::Duration = std::time::Duration::from_millis(300);
/// How far it may drift meanwhile and still be held (points): farther, it is a scroll or a drag.
const TAP_DRIFT: f64 = 24.0;

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Sumi")
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(1440.0, 900.0))
            .with_min_inner_size(LogicalSize::new(640.0, 480.0))
            // opened for a test (SUMI_BACKGROUND set), it leaves the keyboard where it was
            .with_active(std::env::var_os("SUMI_BACKGROUND").is_none());
        // on Linux the desktop's menus match the window to the app's entry (sumi.desktop)
        #[cfg(target_os = "linux")]
        let attributes = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            let attributes = WindowAttributesExtWayland::with_name(attributes, "sumi", "sumi");
            WindowAttributesExtX11::with_name(attributes, "sumi", "Sumi")
        };
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                startup::stopped(&format!("it couldn't open its window: {e}"));
                event_loop.exit();
                return;
            }
        };
        // a pen's lean, which winit's touches leave out (on Wayland the whole pen)
        pen::watch(&window, self.wake.clone());
        // the brushes read while the gallery shows, so the first artwork opens without reading them
        let read = std::thread::Builder::new().name("sumi-read-brushes".to_owned());
        if let Err(e) = read.spawn(|| sumi_core::prepare_brushes(files::brushes_dir())) {
            log::warn!("reading the brushes ahead: {e}");
        }
        // in this machine's order, from the backend the last run used, or the next if that one
        // was at risk when it stopped
        let order = startup::backend_order();
        let from = startup::gpu_start(order);
        // the canvases' pipelines kept between runs, where the GPU can
        sumi_gpu::keep_pipelines_in(files::app_dir());
        // what the start waits for logged while it does
        startup::watch_start(self.wake.clone());
        let tried = startup::gpu_tried();
        let display = event_loop.owned_display_handle();
        let screen = match Screen::new(window, &display, order, from, tried, startup::gpu_trying, self.wake.clone()) {
            Ok((s, backend)) => {
                startup::gpu_made(backend);
                s
            }
            Err(e) => {
                log::error!("no GPU for the window:\n{e}");
                files::tell("Sumi can't draw", &startup::no_gpu_text(&e));
                event_loop.exit();
                return;
            }
        };
        // Screen Size's artwork is the screen's size
        self.gallery.screen_px = screen
            .window
            .current_monitor()
            .map(|m| m.size())
            .filter(|s| s.width > 0 && s.height > 0)
            .map_or(FALLBACK_CANVAS, |s| (s.width, s.height));
        // the app opens on the gallery
        screen.window.request_redraw();
        self.screen = Some(screen);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let _timed =
            Timed(if event == WindowEvent::RedrawRequested { "a frame" } else { "a window event" }, Instant::now());
        if self.projection.as_ref().is_some_and(|p| p.window.id() == id) {
            self.projection_event(event);
            return;
        }
        let Some(event) = self.tap_assist(event) else { return };
        let Some(screen) = self.screen.as_mut() else { return };
        let session = self.session.clone();
        // a finger or a pen pressing brings the on-screen keyboard up for a field it focuses (a
        // tablet's pen that moves the mouse as well as the system's pen)
        match &event {
            WindowEvent::Touch(t) if t.phase == winit::event::TouchPhase::Started => {
                screen.touch_keyboard.touched(Instant::now());
            }
            WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, .. } => {
                screen.touch_keyboard.clicked(crate::pen::mouse_pen().is_some(), Instant::now());
            }
            _ => {}
        }
        // on the canvas Ctrl+X, C and V are the app's shortcuts (a layer cut, copied or pasted,
        // from a clipboard of its own, the system's perhaps empty); a text field keeps them for
        // the system's clipboard
        let canvas_keys = session.is_some() && !screen.egui.egui_ctx().egui_wants_keyboard_input();
        screen.egui.set_clipboard_shortcuts(!canvas_keys);
        // a finger landing on the interface while a hand rests on the canvas takes the pointer over;
        // focus loss can swallow a lift, so no touch is left waiting for one
        if matches!(event, WindowEvent::Focused(false)) {
            self.interface_touches.clear();
        }
        let canvas = self.ui.canvas_rect;
        let heard = self.interface_touches.route(event.clone(), |p| screen.over_interface(p, canvas));
        let mut response = egui_winit::EventResponse { consumed: false, repaint: false };
        for each in &heard {
            let one = screen.egui.on_window_event(&screen.window, each);
            response.consumed |= one.consumed;
            response.repaint |= one.repaint;
        }
        // egui counts every redraw as wanting another; the frames it does want come from its
        // repaint delay, paced in `about_to_wait`
        if response.repaint && event != WindowEvent::RedrawRequested {
            screen.window.request_redraw();
        }
        // F11: the window fills its screen without its frame (a pen display's whole screen for
        // the canvas, as the tablet's), or goes back to a window
        if let WindowEvent::KeyboardInput { event: key, .. } = &event
            && key.state.is_pressed()
            && !key.repeat
            && key.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::F11)
        {
            let full = screen.window.fullscreen().is_none();
            screen.window.set_fullscreen(full.then_some(winit::window::Fullscreen::Borderless(None)));
        }
        match event {
            WindowEvent::CloseRequested => {
                // Keep all open tabs in the gallery, flush file writes, and clean up recovery drafts.
                let waits = self.hide_while_opening();
                if self.close_all_tabs() {
                    files::finish_writing();
                    files::tell_what_was_told();
                    files::flush_notes_on_exit();
                    self.closed = true;
                    event_loop.exit();
                } else if waits && let Some(screen) = &self.screen {
                    screen.window.set_visible(true);
                }
            }
            WindowEvent::Resized(size) => {
                screen.resize(size.width, size.height);
                if let Some(session) = &session {
                    session.resize_window(size.width, size.height);
                    // minimised, time on the artwork stops counting; back, it counts again
                    session.set_tracking(!screen.minimised());
                }
                screen.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(session) = &session {
                    let scale = screen::interface_scale(scale_factor as f32);
                    session.set_display_scale(scale);
                    let interface = scale * screen.egui.egui_ctx().zoom_factor();
                    self.ui.place_canvas(session, interface);
                }
            }
            WindowEvent::RedrawRequested => self.frame(),
            WindowEvent::DroppedFile(path) => {
                self.dropped.push(path);
                screen.window.request_redraw();
            }
            event => {
                let Some(session) = session else { return };
                // with a popover open, a press on the canvas only closes it (a panel alone lets it
                // through, to wait there to be a tap or a drag); while the artwork is being
                // exported, or a plugin finishes a fill, none reaches it (nothing either would end is
                // started)
                let through = self.ui.popover_open && self.ui.panel_lets_through;
                let blocked = (self.ui.popover_open && !through)
                    || files::exporting_since().is_some()
                    || session.pour_finishing();
                session.set_touch_panel_open(through);
                let canvas = self.ui.canvas_rect;
                let over = |p: (f32, f32)| blocked || screen.over_interface(p, canvas);
                if self.input.on_event(&session, &event, response.consumed, over) {
                    screen.window.request_redraw();
                }
            }
        }
    }

    /// A pen read by the app itself moved: its touches and hovering, as winit's would come.
    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        // (the start's watch asks too)
        startup::answered();
        let Some(window) = self
            .screen
            .as_ref()
            .map(|s| (s.window.id(), screen::interface_scale(s.window.scale_factor() as f32) as f64))
        else {
            return;
        };
        for event in pen::take_events(window.1) {
            self.window_event(event_loop, window.0, event);
        }
    }

    /// The app ending without its window closed first (a Mac's Quit, from the app menu or
    /// Cmd+Q, ends it with no close asked): the artwork open kept as closing the window keeps it.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // the backend did its run: the next starts on it again
        startup::gpu_ended();
        // before winit closes the connection the pen is read on
        pen::stop();
        if std::mem::replace(&mut self.closed, true) {
            return;
        }
        self.hide_while_opening();
        if !self.close_all_tabs() {
            log::error!("the artwork open couldn't be kept as the app ended");
        }
        files::finish_writing();
        files::flush_notes_on_exit();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // files opened from the Finder meanwhile come in as files dropped on the window do
        #[cfg(target_os = "macos")]
        {
            let opened = finder::take();
            if !opened.is_empty() {
                self.dropped.extend(opened);
                if let Some(screen) = &self.screen {
                    screen.window.request_redraw();
                }
            }
        }
        if self.screen.as_ref().is_some_and(|s| s.gpu.is_lost()) {
            self.gpu_lost(event_loop);
            return;
        }
        if let Some(fine) = self.screen.as_mut().and_then(Screen::canvases_made) {
            self.canvases_made(fine, event_loop);
            // the gallery's note that they are being made goes
            if let Some(screen) = &self.screen {
                screen.window.request_redraw();
            }
        }
        // what the files written meanwhile had to say; looked at again soon while any is writing
        files::tell_what_was_told();
        if files::take_notes_wakeup()
            && let Some(screen) = &self.screen
        {
            screen.window.request_redraw();
        }
        if files::still_writing() {
            let soon = Instant::now() + Duration::from_millis(250);
            self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
        }
        self.sync_projection(event_loop);
        let Some(screen) = self.screen.as_ref() else { return };
        let Some(session) = self.session.as_ref() else {
            // the gallery: only the interface's own wants
            match self.again {
                Some(due) if Instant::now() >= due => screen.window.request_redraw(),
                Some(due) => {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(due));
                    return;
                }
                None => {}
            }
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        let mut deadline = self.input.next_deadline(session);
        // the touches' waits (a hold, a repeat) run out
        if self.input.tick(session) || !self.input.commands.is_empty() {
            screen.window.request_redraw();
        } else if let Some(due) =
            self.again.or_else(|| (session.wants_frame() && !screen.minimised()).then(Instant::now))
        {
            // what moves by itself (the selection's bands, a fade) draws once a refresh, not as
            // fast as frames can be made
            let due = due.max(self.last_frame + frame_gap(&screen.window));
            if Instant::now() >= due {
                screen.window.request_redraw();
            } else {
                deadline = Some(deadline.map_or(due, |d| d.min(due)));
            }
        }
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl App {
    fn share_from_gallery(&mut self, list: Vec<sumi_core::GalleryArtwork>, format: files::Format, quality: u8) {
        if cfg!(target_os = "linux")
            && !list.is_empty()
            && !self.ui.export_card.busy()
            && self.destination.is_none()
            && !file_chooser::busy()
        {
            let response = if let [one] = list.as_slice() {
                let name = files::export_suggested_name(one.name.clone(), format);
                file_chooser::save(&format!("Share {}", format.name()), format.extension(), &name)
            } else {
                file_chooser::folder(&format!("Share as {}", format.name()))
            };
            self.destination = Some(AwaitingDestination {
                response: Some(response),
                action: DestinationAction::Share(list, format, quality),
                source: None,
            });
            if let Some(screen) = &self.screen {
                screen.window.request_redraw();
            }
        } else if !cfg!(target_os = "linux") {
            files::share_artworks(&list, format, quality, &mut self.ui.export_card);
        }
    }

    fn complete_destination(&mut self) {
        let Some(pending) = self.destination.as_mut() else { return };
        let selected = file_chooser::poll(&mut pending.response);
        if pending.response.is_some() {
            return;
        }
        let Some(pending) = self.destination.take() else { return };
        let Some(path) = selected.and_then(|paths| paths.into_iter().next()) else { return };
        if let Some(source) = pending.source
            && !self.session.as_ref().is_some_and(|current| Arc::ptr_eq(current, &source))
        {
            log::warn!("ignoring destination: the artwork changed before the file was selected");
            return;
        }
        match pending.action {
            DestinationAction::SaveAs => {
                if let Some(session) = self.session.clone() {
                    files::save_at(&session, &mut self.ui, path);
                }
            }
            DestinationAction::Export(format, quality) => {
                if let Some(session) = self.session.clone() {
                    let folder = self.ui.artwork_dir.clone().unwrap_or_default();
                    files::export_to(&session, format, &path, &folder, quality, &mut self.ui.export_card);
                }
            }
            DestinationAction::PluginExport(key) => {
                if let Some(session) = self.session.clone() {
                    files::export_plugin_to(&session, &key, &path, &mut self.ui.export_card);
                }
            }
            DestinationAction::Share(list, format, quality) => {
                files::share_artworks_to(&list, format, quality, &mut self.ui.export_card, path);
            }
        }
    }

    /// Shows `session` in the window, in place of the artwork open.
    fn show(&mut self, session: Arc<CanvasSession>) {
        let Some(screen) = self.screen.as_mut() else { return };
        let size = screen.window.inner_size();
        let scale = screen::interface_scale(screen.window.scale_factor() as f32);
        session.set_display_scale(scale);
        // the system's ask for less motion: a dropped colour's fill shows at once
        session.set_reduce_motion(colour_drop::reduce_motion());
        // until it shows, a driver crashing counts against the backend (unless a canvas has drawn
        // on it before)
        startup::canvas_opening();
        // Upload layers in background only the first time a session meets the GPU; cached tab
        // switches activate immediately.
        if !session.canvas_made() {
            let (gpu, opened) = (screen.gpu.clone(), session.clone());
            self.opening = Some((Instant::now(), std::thread::spawn(move || opened.use_gpu(gpu))));
        } else {
            self.opening = None;
        }
        // the brushes as the last artwork left them
        if let Some(last) = &self.session {
            files::keep_brushes(last);
        }
        session.open_brushes(files::brushes_dir());
        let interface = scale * screen.egui.egui_ctx().zoom_factor();
        let window = egui::vec2(size.width as f32 / interface, size.height as f32 / interface);
        self.ui.opened(&session, interface, window);
        session.show_in(size.width, size.height);
        self.input = input::Input::default();
        // touches from the artwork just left must not follow onto this one
        self.interface_touches.clear();
        // time on it counts while it is shown (not while the window is minimised)
        session.set_tracking(!screen.minimised());
        self.session = Some(session);
        screen.window.request_redraw();
    }

    /// The brush studio's drawing pad: its canvas made when the studio opens (the size the pad
    /// shows at, on this device), drawn into its picture each frame, and let go when it closes.
    /// True while the pad wants another frame.
    fn studio_pad(&mut self, session: &Arc<CanvasSession>) -> bool {
        let Some(screen) = self.screen.as_mut() else { return false };
        let studio = &mut self.ui.studio;
        if !studio.open {
            // closing the studio lets its texture go first: the picture goes whether or not
            studio.pad_texture = None;
            screen.drop_pad();
            return false;
        }
        let ppp = screen.egui.egui_ctx().pixels_per_point();
        let Some(rect) = studio.pad_rect else { return true };
        let size = ((rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32);
        if size.0 < 2 || size.1 < 2 {
            return true;
        }
        if studio.pad.is_none() {
            // a new pad is shown afresh: the picture an earlier one was shown in (the studio closed
            // without it being let go) would be drawn into without the new pad ever being told its
            // size and view, and the pad would take no strokes
            screen.drop_pad();
            let pad = CanvasSession::new(size.0, size.1);
            pad.use_gpu(screen.gpu.clone());
            pad.set_display_scale(ppp);
            studio.start_pad(pad, session);
        }
        let Some(pad) = studio.pad.clone() else { return false };
        studio.pad_texture = Some(screen.draw_pad(&pad, size, self.started));
        pad.wants_frame()
    }

    /// Runs the interface, draws the canvas and the interface over it, and does what was asked.
    fn frame(&mut self) {
        if self.screen.is_none() {
            return;
        }
        // on OpenGL nothing is drawn while the canvases' pipelines are made (see
        // `Screen::gl_busy`), and nothing that would draw is taken in: looked at again soon (the
        // window answers meanwhile)
        if self.screen.as_ref().is_some_and(Screen::gl_busy) {
            self.again = Some(Instant::now() + Duration::from_millis(100));
            return;
        }
        self.complete_destination();
        self.take_dropped();
        self.imported();
        self.artwork_read();
        self.photo_read();
        let Some(screen) = self.screen.as_mut() else { return };
        let Some(session) = self.session.clone() else {
            self.gallery_frame();
            return;
        };
        self.last_frame = Instant::now();
        // the canvas made: drawn from now on; a slow one says it is opening
        if self.opening.as_ref().is_some_and(|(_, made)| made.is_finished())
            && let Some((_, made)) = self.opening.take()
        {
            let _ = made.join();
        }
        // the gallery's animated Share, now there is a canvas to read the frames from
        if self.opening.is_none()
            && let Some(format) = self.share_once_made.take()
        {
            self.ui.share_animated_from_gallery(format);
        }
        let slow = self.opening.as_ref().is_some_and(|(since, _)| since.elapsed() >= SLOW_OPENING)
            || self.importing.as_ref().is_some_and(|i| i.since.elapsed() >= SLOW_OPENING);
        // the gallery stays as it is until there is a canvas to zoom into
        if self.opening.is_some()
            && let Some(zoom) = self.zoom.as_mut().filter(|z| z.opening)
        {
            zoom.hold();
        }
        // a plugin finishing a fill: after a moment it says so
        let finishing = session.pour_finishing();
        self.finishing_since = finishing.then(|| self.finishing_since.unwrap_or_else(Instant::now));
        let finishing_slowly = self.finishing_since.is_some_and(|since| since.elapsed() >= SLOW_OPENING);
        // an export shows its own card; the veil is for a slow save
        let exporting = !self.ui.export_card.busy()
            && files::exporting_since().is_some_and(|since| since.elapsed() >= SLOW_OPENING);
        // a canvas opening while the pipelines are still being made waits for them: it says so
        let opening = opening_words(self.opening.is_some() && screen.canvases_waited().is_some());
        screen.size_interface(self.ui.plugins(), Some(session.as_ref()));
        // the strokes heard while a plugin makes their sound
        self.stroke_sound.follow(Some(&session), self.ui.plugins().makes_stroke_sound());
        let mut raw = screen.egui.take_egui_input(&screen.window);
        if let Some(forced) = screen::forced_ppp()
            && let Some(viewport) = raw.viewports.get_mut(&egui::ViewportId::ROOT)
        {
            // egui-winit takes the window's own scale each frame: a fixed one must replace it here
            viewport.native_pixels_per_point = Some(forced);
        }
        let mut editor_file_choice = None;
        let output = screen.egui.egui_ctx().clone().run_ui(raw, |ui| {
            self.ui.show(ui, &session, &mut self.input);
            file_chooser::show(ui.ctx());
            if let Some((picker, _)) = self.file_picker.as_mut() {
                editor_file_choice = picker.show(ui.ctx());
            }
            // opening: the gallery over it, growing from the artwork's picture
            if let Some(zoom) = self.zoom.as_ref().filter(|z| z.opening) {
                zoom.over_canvas(ui.ctx(), &mut self.gallery, &mut self.ui.look);
            }
            if slow {
                veil(ui.ctx(), opening);
            } else if exporting {
                veil(ui.ctx(), "Exporting…");
            } else if finishing_slowly {
                veil(ui.ctx(), "Finishing the fill…");
            }
        });
        let pad_soon = self.studio_pad(&session);
        let Some(screen) = self.screen.as_mut() else { return };
        self.again = screen.draw(Some(&session), self.started, output).map(|after| Instant::now() + after);
        if pad_soon {
            self.again = Some(Instant::now());
        }
        // looked at again soon while the canvas is being made, an artwork read or saved as, or a
        // fill finished
        let saving = self.poll_saves();
        if saving || self.opening.is_some() || self.importing.is_some() || finishing {
            let soon = Instant::now() + Duration::from_millis(50);
            self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
        }
        let edits = session.edits();
        self.sync_active_tab_from_ui();
        let mut saved = edits == self.ui.saved_edits;
        if let Some(active) = self.active_tab.and_then(|i| self.tabs.get_mut(i)) {
            saved = active.is_saved(edits);
            if saved && active.has_recovery {
                autosave::remove_recovery(active.id);
                active.has_recovery = false;
            }
        }
        self.tick_recovery(&session, edits);
        self.sync_ui_tabs();
        let unsaved = if saved { "" } else { " •" };
        let title = format!("{}{unsaved} — Sumi", session.name());
        if title != self.title {
            if let Some(screen) = &self.screen {
                screen.window.set_title(&title);
            }
            self.title = title;
        }
        // looked at again until a save has it (autosaves come in on their own)
        if !saved {
            let soon = Instant::now() + Duration::from_secs(1);
            self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
        }
        self.zoom_on();
        // Project canvas shows the canvas as just drawn
        if let (Some(p), Some(screen)) = (self.projection.as_mut(), &self.screen) {
            p.draw(&screen.gpu, Some(&session));
        }
        if std::mem::take(&mut self.ui.keep_brushes) {
            // off the window's thread: a library with many brushes brought in is tens of megabytes
            // when something in it changed (a brush chosen only writes the choices)
            let kept = Arc::clone(&session);
            let thread = std::thread::Builder::new().name("sumi-keep-brushes".to_owned());
            if let Err(e) = thread.spawn(move || files::keep_brushes(&kept)) {
                log::warn!("keeping the brushes on a thread of their own: {e}");
                files::keep_brushes(&session);
            }
        }
        for action in std::mem::take(&mut self.ui.actions) {
            self.act(action, &session);
        }
        if let Some(choice) = editor_file_choice
            && let Some((picker, folder)) = self.file_picker.take()
            && let gallery_file_picker::Choice::Files(paths) = choice
            && picker.kind() == gallery_file_picker::Kind::Artwork
        {
            log::info!("editor Open selected {} file(s)", paths.len());
            self.queue_open_artworks(paths, folder);
        }
    }

    /// The gallery over the whole window, and what a tap in it asked for.
    fn gallery_frame(&mut self) {
        let Some(screen) = self.screen.as_mut() else { return };
        self.last_frame = Instant::now();
        screen.size_interface(self.ui.plugins(), None);
        self.stroke_sound.follow(None, false);
        let raw = screen.egui.take_egui_input(&screen.window);
        let mut asked = None;
        let mut file_choice = None;
        let (gallery, interface) = (&mut self.gallery, &mut self.ui);
        let file_picker = &mut self.file_picker;
        let closing = self.zoom.as_ref().filter(|z| !z.opening);
        let reading = match (&self.importing, &self.reading_artwork, &self.reading_photo) {
            (None, None, None) => None,
            (importing, opening, photo) => Some(
                importing.as_ref().is_some_and(|i| i.since.elapsed() >= SLOW_OPENING)
                    || opening.as_ref().is_some_and(|(since, ..)| since.elapsed() >= SLOW_OPENING)
                    || photo.as_ref().is_some_and(|(since, ..)| since.elapsed() >= SLOW_OPENING),
            ),
        };
        // the canvases' pipelines still being made after a moment: said at the gallery's foot
        let waited = screen.canvases_waited();
        // (on OpenGL from the first frame, which stays while they are made)
        let getting_ready = waited.is_some_and(|w| w >= CANVASES_SLOW) || screen.canvases_later();
        let output = screen.egui.egui_ctx().clone().run_ui(raw, |ui| {
            crate::panel::layers_dock_at(ui.ctx(), None);
            interface.style_once(ui.ctx());
            // closing: the gallery settling back into place, the canvas fading over it
            // otherwise in its place (a closing zoom cut short leaves nothing behind)
            match closing {
                Some(zoom) => zoom.over_gallery(ui.ctx()),
                None => zoom::Zoom::end(ui.ctx()),
            }
            // the New canvas list offers the kinds of artwork the plugins on make
            gallery.kinds = interface.plugins().kinds();
            asked = gallery.show(ui.ctx(), &mut interface.look, &interface.colours);
            file_chooser::show(ui.ctx());
            if let Some((picker, _)) = file_picker.as_mut() {
                file_choice = picker.show(ui.ctx());
            }
            // a pen's buttons do nothing here, and nothing in the artwork opened next either
            crate::pen::take_button_presses();
            // a share from the gallery shows its card there
            interface.export_card.show(ui.ctx(), &mut interface.look);
            interface.plugin_alert(ui.ctx());
            // import/export notes that arrived with no artwork open wait here until the gallery
            interface.note_alert(ui.ctx());
            if reading == Some(true) {
                opening_veil(ui.ctx());
            } else if getting_ready {
                getting_ready_note(ui.ctx());
            }
        });
        self.again = screen.draw(None, self.started, output).map(|after| Instant::now() + after);
        if self.title != "Sumi" {
            screen.window.set_title("Sumi");
            self.title = "Sumi".into();
        }
        // looked at again soon while an artwork is read, and once the pipelines have taken long
        // enough to say so (once made, the window is asked to draw again)
        let mut soon = match waited {
            _ if reading.is_some() => Some(Instant::now() + Duration::from_millis(50)),
            Some(waited) if !getting_ready => Some(Instant::now() + CANVASES_SLOW.saturating_sub(waited)),
            _ => None,
        };
        if self.poll_saves() {
            let save_soon = Instant::now() + Duration::from_millis(50);
            soon = Some(soon.map_or(save_soon, |due| due.min(save_soon)));
            self.sync_ui_tabs();
        }
        if let Some(soon) = soon {
            self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
        }
        let dirty_tabs = std::mem::take(&mut self.gallery.dirty_tabs);
        let renamed = std::mem::take(&mut self.gallery.renamed_artworks);
        if dirty_tabs || !renamed.is_empty() {
            let all_entries = dirty_tabs.then(|| self.gallery.store.list(None));
            let removed = reconcile_open_tabs(&mut self.tabs, all_entries.as_deref(), renamed);
            for rid in removed {
                autosave::remove_recovery(rid);
            }
            self.sync_ui_tabs();
            self.refresh_gallery_recoveries();
        }
        self.zoom_on();
        // Project canvas is black while the gallery shows
        if let (Some(p), Some(screen)) = (self.projection.as_mut(), &self.screen) {
            p.draw(&screen.gpu, None);
        }
        if let Some(choice) = file_choice {
            if let Some((picker, folder)) = self.file_picker.take() {
                match choice {
                    gallery_file_picker::Choice::Cancel => {}
                    gallery_file_picker::Choice::Files(paths) if picker.kind() == gallery_file_picker::Kind::Photo => {
                        if let Some(path) = paths.into_iter().next() {
                            log::info!("gallery Photo selected {}", path.display());
                            let reading = std::thread::spawn(move || files::picture_artwork(&path));
                            self.reading_photo = Some((Instant::now(), folder, reading));
                        }
                    }
                    gallery_file_picker::Choice::Files(paths) => {
                        log::info!("gallery Import selected {} file(s)", paths.len());
                        self.import(paths, folder);
                    }
                }
            }
            return;
        }
        if self.file_picker.is_some() {
            return;
        }
        // while an artwork, a photo or an import is being read, the first tap stands: another
        // artwork, a new one or a photo isn't opened over it
        let busy = self.reading_artwork.is_some() || self.reading_photo.is_some() || self.importing.is_some();
        match asked {
            // read on a thread of its own; one at a time
            Some(gallery::Asked::Open(dir)) => {
                if !busy {
                    if let Some(idx) = self.tabs.iter().position(|t| t.artwork_dir == dir) {
                        self.switch_to_tab(idx);
                    } else {
                        self.read_artwork(dir, None);
                    }
                }
            }
            Some(gallery::Asked::OpenRecovery(rec_id, path)) => {
                if !busy {
                    self.queue_open_recovery(rec_id, path, self.gallery.folder());
                }
            }
            Some(gallery::Asked::New(preset, folder)) => {
                if !busy {
                    let session = files::new_from_preset(&preset);
                    let dir = self.gallery.store.new_folder(folder);
                    // its time-lapse made as the preset says
                    files::keep_preset_time_lapse(&preset, &dir);
                    self.open_artwork(session, dir);
                    self.ui.started_new();
                }
            }
            Some(gallery::Asked::ScreenSize(folder)) => {
                if !busy {
                    let (w, h) = self.gallery.screen_px;
                    let session = CanvasSession::new(w, h);
                    session.set_new_profile(sumi_core::P3.into());
                    let dir = self.gallery.store.new_folder(folder);
                    self.open_artwork(session, dir);
                    self.ui.started_new();
                }
            }
            // a plugin's kind of artwork, the screen's size, its plugin keeping it
            Some(gallery::Asked::PluginKind(kind, folder)) => {
                let (w, h) = self.gallery.screen_px;
                let canvas = self.ui.plugins_shared().open_canvas(kind.clone(), w, h, None);
                match canvas {
                    Some(canvas) if !busy => {
                        let session = CanvasSession::new(w, h);
                        session.set_new_profile(sumi_core::P3.into());
                        if session.attach_plugin_canvas(kind, canvas) {
                            let dir = self.gallery.store.new_folder(folder);
                            self.open_artwork(session, dir);
                            self.ui.started_new();
                        }
                    }
                    Some(_) => {}
                    None => files::say("The plugin couldn't make this artwork."),
                }
            }
            Some(gallery::Asked::Share(list, format)) => self.share_from_gallery(list, format, 100),
            Some(gallery::Asked::SharePdf(list, quality)) => {
                self.share_from_gallery(list, files::Format::Pdf, quality);
            }
            Some(gallery::Asked::DragOut(artwork)) => self.drag_out(&artwork),
            // opened (read as Open reads it), then shared
            Some(gallery::Asked::ShareAnimated(artwork, format)) => {
                if !busy {
                    self.read_artwork(artwork.dir, Some(format));
                }
            }
            // read on a thread of its own (a large photo takes a while); one at a time
            Some(gallery::Asked::Photo(folder)) => {
                if !busy {
                    if cfg!(target_os = "linux") {
                        self.file_picker =
                            Some((gallery_file_picker::Picker::new(gallery_file_picker::Kind::Photo), folder));
                        if let Some(screen) = &self.screen {
                            screen.window.request_redraw();
                        }
                    } else if let Some(path) = files::pick_picture() {
                        let reading = std::thread::spawn(move || files::picture_artwork(&path));
                        self.reading_photo = Some((Instant::now(), folder, reading));
                    }
                }
            }
            Some(gallery::Asked::Import(folder)) => {
                if cfg!(target_os = "linux") && self.destination.is_none() && !file_chooser::busy() {
                    self.file_picker =
                        Some((gallery_file_picker::Picker::new(gallery_file_picker::Kind::Import), folder));
                    if let Some(screen) = &self.screen {
                        screen.window.request_redraw();
                    }
                } else if !cfg!(target_os = "linux")
                    && let Some(paths) = files::pick_import()
                {
                    self.import(paths, folder);
                }
            }
            None => {}
        }
    }

    /// Shows `session`, kept in the gallery's folder `dir`.
    /// Project canvas: its window opened on a second display while it is on and there is one
    /// (the displays looked at once a second), closed otherwise.
    fn sync_projection(&mut self, event_loop: &ActiveEventLoop) {
        let Some(screen) = &self.screen else { return };
        if !self.ui.project_canvas() {
            self.projection = None;
            return;
        }
        if self.displays_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.displays_seen = Some(Instant::now());
        let second = projection::second_display(event_loop, &screen.window);
        // gone, or the main window moved onto its display: opened again where it now goes
        if self.projection.as_ref().is_some_and(|p| Some(&p.monitor) != second.as_ref()) {
            self.projection = None;
        }
        if self.projection.is_none()
            && let Some(monitor) = second
        {
            self.projection = projection::Projection::open(event_loop, monitor, &screen.gpu);
            if let Some(p) = &self.projection {
                p.window.request_redraw();
            }
        }
    }

    /// An event of Project canvas's window.
    fn projection_event(&mut self, event: WindowEvent) {
        let (Some(screen), Some(projection)) = (&self.screen, self.projection.as_mut()) else { return };
        match event {
            WindowEvent::Resized(size) => {
                projection.resize(&screen.gpu, size.width, size.height);
                projection.window.request_redraw();
            }
            WindowEvent::RedrawRequested => projection.draw(&screen.gpu, self.session.as_deref()),
            // closed there: Project canvas goes off
            WindowEvent::CloseRequested => {
                self.projection = None;
                self.ui.stop_projecting();
            }
            _ => {}
        }
    }

    /// While the gallery zooms, another frame soon; once done, everything back in its place.
    fn zoom_on(&mut self) {
        let Some(zoom) = &self.zoom else { return };
        if zoom.done() {
            self.zoom = None;
            if let Some(screen) = &self.screen {
                zoom::Zoom::end(screen.egui.egui_ctx());
                screen.window.request_redraw();
            }
        } else {
            self.again = Some(Instant::now());
        }
    }

    fn open_artwork(&mut self, session: Arc<CanvasSession>, dir: String) {
        if let Some(idx) = self.tabs.iter().position(|t| t.artwork_dir == dir) {
            self.switch_to_tab(idx);
            return;
        }
        self.sync_active_tab_from_ui();
        if let Some(prev) = self.session.as_ref() {
            prev.set_tracking(false);
            self.ui.closing(prev);
            prev.trim_memory();
        }
        // a plugin's own artwork goes to its plugin (on); else it shows what it last drew
        if session.plugin_kind().is_some() && !session.open_plugin_artwork(self.ui.plugins_shared()) {
            log::warn!("an artwork of a plugin's that isn't on opened as what it last drew");
        }
        // kept saved as it changes, as the tablet's
        Arc::clone(&session).start_autosave(dir.clone());
        let id = autosave::next_session_id();
        let edits = session.edits();
        self.tabs.push(OpenTab {
            id,
            session: Arc::clone(&session),
            artwork_dir: dir.clone(),
            path: None,
            saved_edits: edits,
            last_recovery_edits: edits,
            last_recovery_at: Instant::now(),
            has_recovery: false,
        });
        self.active_tab = Some(self.tabs.len() - 1);
        self.ui.artwork_dir = Some(dir.clone());
        self.artwork = Some(dir);
        self.ui.path = None;
        self.ui.saved_edits = edits;
        self.sync_ui_tabs();
        self.show(session);
    }

    fn sync_active_tab_from_ui(&mut self) {
        if let Some(active) = self.active_tab.and_then(|i| self.tabs.get_mut(i)) {
            active.path = self.ui.path.clone();
            active.saved_edits = self.ui.saved_edits;
        }
    }

    fn sync_ui_tabs(&mut self) {
        self.ui.tabs = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| crate::chrome::TabItem {
                id: tab.id,
                title: tab.session.name(),
                unsaved: !tab.is_saved(tab.session.edits()),
                active: self.active_tab == Some(i),
            })
            .collect();
    }

    fn switch_to_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.active_tab == Some(index) && self.session.is_some() {
            return;
        }
        self.sync_active_tab_from_ui();
        if let Some(prev) = self.session.clone() {
            prev.set_tracking(false);
            self.ui.closing(&prev);
            prev.trim_memory();
        }
        let Some(tab) = self.tabs.get(index) else { return };
        let session = Arc::clone(&tab.session);
        let dir = tab.artwork_dir.clone();
        let path = tab.path.clone();
        let saved_edits = tab.saved_edits;
        self.active_tab = Some(index);
        self.ui.artwork_dir = Some(dir.clone());
        self.artwork = Some(dir.clone());
        self.ui.path = path;
        self.ui.saved_edits = saved_edits;
        Arc::clone(&session).start_autosave(dir);
        self.sync_ui_tabs();
        self.show(session);
    }

    /// Drains completed background Save As jobs and updates whichever tab owns each session.
    fn poll_saves(&mut self) -> bool {
        let (busy, completed) = self.ui.poll_saved_as();
        for (sess, path, edits) in completed {
            if let Some(tab) = self.tabs.iter_mut().find(|t| Arc::ptr_eq(&t.session, &sess)) {
                tab.path = Some(path.clone());
                tab.saved_edits = edits;
                if tab.has_recovery && sess.edits() == edits {
                    autosave::remove_recovery(tab.id);
                    tab.has_recovery = false;
                }
            }
            if self.session.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &sess)) {
                self.ui.path = Some(path);
                self.ui.saved_edits = edits;
            }
        }
        busy
    }

    fn refresh_gallery_recoveries(&mut self) {
        let active_ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.gallery.refresh_recoveries(&active_ids);
    }

    fn finish_recovery(&mut self) {
        let Some((tab_id, snap_edits, handle)) = self.recovery_write.take() else { return };
        let tab = self.tabs.iter_mut().find(|tab| tab.id == tab_id);
        let result = handle.join();
        if let Some(tab) = tab {
            tab.last_recovery_at = Instant::now();
            if matches!(&result, Ok(Ok(_))) {
                tab.last_recovery_edits = snap_edits;
                tab.has_recovery = !tab.is_saved(tab.session.edits());
                if !tab.has_recovery {
                    autosave::remove_recovery(tab.id);
                }
            }
        }
        match result {
            Ok(Err(err)) => log::warn!("crash recovery snapshot failed: {err}"),
            Err(_) => log::warn!("crash recovery snapshot thread panicked"),
            Ok(Ok(_)) => {}
        }
    }

    fn tick_recovery(&mut self, session: &Arc<CanvasSession>, edits: u64) {
        if let Some((_, _, worker)) = &self.recovery_write {
            if worker.is_finished() {
                self.finish_recovery();
            } else {
                let soon = Instant::now() + Duration::from_millis(250);
                self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
                return;
            }
        }
        if !self.ui.crash_recovery_enabled() || self.opening.is_some() || !session.is_idle() {
            return;
        }
        let Some(tab) = self.active_tab.and_then(|i| self.tabs.get(i)) else { return };
        if tab.is_saved(edits) || edits == tab.last_recovery_edits {
            return;
        }
        let due = tab.last_recovery_at + Duration::from_secs(90);
        if Instant::now() < due {
            self.again = Some(self.again.map_or(due, |next| next.min(due)));
            return;
        }
        let identity = autosave::RecoveryIdentity {
            session_id: tab.id,
            name: session.name(),
            original: tab.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            artwork_dir: Some(tab.artwork_dir.clone()),
            generation: edits,
            saved_unix: autosave::now_unix(),
        };
        let sess = Arc::clone(session);
        let tab_id = tab.id;
        let seed =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let handle = std::thread::spawn(move || autosave::write_recovery_from_session(&identity, &sess, seed));
        self.recovery_write = Some((tab_id, edits, handle));
        let soon = Instant::now() + Duration::from_millis(250);
        self.again = Some(self.again.map_or(soon, |due| due.min(soon)));
    }

    /// Tap Assistance: for its first moments a lone finger's touch stays where it landed (its
    /// moves held back, its lift put back there), so a tap that drifts still lands where it began.
    /// More fingers, a pen, a touch held longer, or one gone farther than a drift (a list scrolled)
    /// go on as they are. None: the event is held back.
    fn tap_assist(&mut self, event: WindowEvent) -> Option<WindowEvent> {
        let WindowEvent::Touch(touch) = &event else { return Some(event) };
        // (a finger may give a pressure too: the system says which it is)
        let pen = crate::pen::is_pen(touch.id).unwrap_or(touch.force.is_some());
        if !self.ui.tap_assistance() || pen {
            return Some(event);
        }
        let held = self.tap_held.filter(|(id, _, _)| *id == touch.id);
        let drift = TAP_DRIFT
            * self.screen.as_ref().map_or(1.0, |s| screen::interface_scale(s.window.scale_factor() as f32) as f64);
        match touch.phase {
            // a second finger lets the first go on as it is
            winit::event::TouchPhase::Started if self.tap_held.is_some() => self.tap_held = None,
            winit::event::TouchPhase::Started => self.tap_held = Some((touch.id, touch.location, Instant::now())),
            winit::event::TouchPhase::Moved => match held {
                Some((_, at, since))
                    if since.elapsed() <= TAP_HOLD
                        && (touch.location.x - at.x).hypot(touch.location.y - at.y) <= drift =>
                {
                    return None;
                }
                Some(_) => self.tap_held = None,
                None => {}
            },
            winit::event::TouchPhase::Ended => {
                if let Some((_, at, _)) = held {
                    self.tap_held = None;
                    return Some(WindowEvent::Touch(winit::event::Touch { location: at, ..*touch }));
                }
            }
            winit::event::TouchPhase::Cancelled => self.tap_held = None,
        }
        Some(event)
    }

    /// Files dropped on the window: on the canvas its pictures are inserted; on the gallery they
    /// come in as Import brings them (an artwork, a picture, or a model with its files).
    fn take_dropped(&mut self) {
        if self.file_picker.is_some() || self.ui.file_picker_open() || file_chooser::busy() {
            if !self.dropped.is_empty() {
                log::warn!("ignoring {} dropped file(s) while a file chooser is open", self.dropped.len());
                self.dropped.clear();
            }
            return;
        }
        let paths = std::mem::take(&mut self.dropped);
        // a plugin file is asked about wherever it lands
        let (plugins, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| files::is_plugin_file(p));
        if let Some(path) = plugins.first() {
            self.ui.offer_plugin_file(path);
        }
        if paths.is_empty() {
            return;
        }
        if let Some(session) = self.session.clone() {
            self.ui.dropped(&session, &paths);
            return;
        }
        self.import(paths, self.gallery.folder());
    }

    /// An editor Open joins the same background artwork-reading queue as before.
    fn queue_open_artworks(&mut self, paths: Vec<std::path::PathBuf>, folder: Option<String>) {
        match &mut self.importing {
            Some(importing) => importing.rest.push_back((paths, None)),
            None => self.importing = Importing::next([(paths, None)].into(), folder),
        }
    }

    fn queue_open_recovery(&mut self, session_id: u64, path: std::path::PathBuf, folder: Option<String>) {
        match &mut self.importing {
            Some(importing) => importing.rest.push_back((vec![path], Some(session_id))),
            None => self.importing = Importing::next([(vec![path], Some(session_id))].into(), folder),
        }
    }

    /// Files brought into the gallery (picked with Import, or dropped on it) into `folder`:
    /// palettes join the colour panel's, brushes wait for a canvas to open, and the rest come in as
    /// an artwork (a package, a PSD, a PDF, a picture, or a model with its files).
    fn import(&mut self, paths: Vec<std::path::PathBuf>, folder: Option<String>) {
        let (palettes, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| files::is_palette_file(p));
        if !palettes.is_empty() {
            let store = &self.ui.colours.palettes;
            let added = palettes.iter().filter(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                std::fs::read(p).is_ok_and(|bytes| store.import_file(bytes, name))
            });
            files::say(if added.count() > 0 { "Palette added." } else { "This palette can't be read." });
        }
        let (brushes, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| files::is_brush_file(p));
        if !brushes.is_empty() {
            files::keep_pending_brushes(&brushes);
        }
        // a model takes the files picked with it; else each is an artwork of its own, the one
        // before kept (closed) as the next comes in
        let artworks: std::collections::VecDeque<(Vec<std::path::PathBuf>, Option<u64>)> =
            if paths.iter().any(|p| files::is_model_file(p)) {
                [(paths, None)].into()
            } else {
                paths.into_iter().map(|p| (vec![p], None)).collect()
            };
        // after any already coming in
        match &mut self.importing {
            Some(importing) => importing.rest.extend(artworks),
            None => self.importing = Importing::next(artworks, folder),
        }
    }

    /// Starts reading the artwork in gallery folder `dir` on a thread of its own, to open it (to
    /// share it as `shared_as`, if given).
    fn read_artwork(&mut self, dir: String, shared_as: Option<animated_export::Animated>) {
        let folder = dir.clone();
        let reading = std::thread::spawn(move || CanvasSession::open(folder).map_err(|e| e.to_string()));
        self.reading_artwork = Some((Instant::now(), dir, shared_as, reading));
    }

    /// The artwork opened from the gallery, once read: shown, the gallery zooming into its
    /// picture (unless another was opened meanwhile); or, opened to be shared, shared.
    fn artwork_read(&mut self) {
        let Some((_, dir, shared_as, reading)) = self.reading_artwork.take_if(|(.., r)| r.is_finished()) else {
            return;
        };
        let read = reading.join().unwrap_or_else(|_| Err("it stopped".to_owned()));
        if self.session.is_some() {
            return;
        }
        match read {
            Ok(session) if shared_as.is_some() => {
                self.open_artwork(session, dir);
                self.share_once_made = shared_as;
            }
            Ok(session) => {
                let cell = self.gallery.picture_of(&dir);
                self.open_artwork(Arc::clone(&session), dir);
                // the gallery fades into the canvas (or appears at once when motion is reduced)
                if !colour_drop::reduce_motion()
                    && let (Some(cell), Some(screen)) = (cell, &self.screen)
                {
                    let size = screen.window.inner_size();
                    let scale = screen::interface_scale(screen.window.scale_factor() as f32)
                        * screen.egui.egui_ctx().zoom_factor();
                    self.zoom = Some(zoom::Zoom::opening(&session, cell, (size.width, size.height), scale));
                }
            }
            Err(e) => files::tell("Can't open the artwork", &e),
        }
    }

    /// The gallery's Photo, once read: a new artwork of the picture, opened (unless another was
    /// opened meanwhile).
    fn photo_read(&mut self) {
        let Some((_, folder, reading)) = self.reading_photo.take_if(|(.., r)| r.is_finished()) else { return };
        let read = reading.join().unwrap_or_else(|_| Err("it stopped".to_owned()));
        if self.session.is_some() {
            return;
        }
        match read {
            Ok(session) => {
                let dir = self.gallery.store.new_folder(folder);
                self.open_artwork(session, dir);
                self.ui.started_new();
            }
            Err(e) => files::tell("Can't open the picture", &e),
        }
    }

    /// An artwork read meanwhile, opened (the one open before kept), and the next one read.
    fn imported(&mut self) {
        let Some(importing) = self.importing.take_if(|i| i.stage.is_finished()) else { return };
        let Importing { since, stage, folder, recovery_id, rest } = importing;
        let (session, dir) = match stage {
            ImportStage::Reading(reading) => {
                let Ok(Some((session, package))) = reading.join() else {
                    self.importing = Importing::next(rest, folder);
                    return;
                };
                if self.session.is_some() {
                    self.sync_active_tab_from_ui();
                }
                let dir = self.gallery.store.new_folder(folder.clone());
                // a package's time-lapse taken in on its own thread first, the window veiled
                if let Some(package) = package {
                    let into = dir.clone();
                    let taking = std::thread::spawn(move || timelapse::take_package(&package, &into));
                    let stage = ImportStage::TakingTimeLapse(taking, session, dir);
                    self.importing = Some(Importing { since, stage, folder, recovery_id, rest });
                    return;
                }
                (session, dir)
            }
            ImportStage::TakingTimeLapse(taking, session, dir) => {
                let _ = taking.join();
                (session, dir)
            }
        };
        // a model is a new artwork painting on it
        let model = session.model_info().is_some();
        self.open_artwork(session, dir.clone());
        if let Some(rec_id) = recovery_id
            && self.session.as_ref().is_some_and(|s| s.save(dir).is_ok())
        {
            autosave::remove_recovery(rec_id);
            self.refresh_gallery_recoveries();
        }
        if model {
            self.ui.started_new();
        }
        self.importing = Importing::next(rest, folder);
    }

    /// An artwork dragged out of the window: written as Drag and Drop export's file format says,
    /// then dragged on as that file, for wherever it is let go (the system's drag carries it).
    #[cfg(any(windows, target_os = "macos"))]
    fn drag_out(&mut self, artwork: &sumi_core::GalleryArtwork) {
        let format = self.ui.drag_format();
        let Some(screen) = self.screen.as_mut() else { return };
        let path = match files::drag_file(artwork, format) {
            Ok(path) => path,
            Err(e) => {
                files::tell("Can't drag it out", &e);
                return;
            }
        };
        let image = drag::Image::Raw(files::drag_picture(&artwork.dir, 256).unwrap_or_default());
        let item = drag::DragItem::Files(vec![path]);
        if let Err(e) = drag::start_drag(&*screen.window, item, image, |_, _| {}, drag::Options::default()) {
            log::warn!("dragging an artwork out: {e}");
        }
        // the button is let go inside the system's drag (on Windows once it is over; a Mac's
        // goes on by itself), which egui never hears
        let pos = screen.egui.egui_ctx().input(|i| i.pointer.latest_pos()).unwrap_or(egui::Pos2::ZERO);
        screen.egui.egui_input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        screen.window.request_redraw();
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn drag_out(&mut self, _artwork: &sumi_core::GalleryArtwork) {}

    /// The graphics device was lost (its driver reset or stopped), and all it held: nothing is
    /// saved from it (the gallery keeps the artwork as it was last saved, seconds before); the
    /// windows go, and the app says so and starts again.
    fn gpu_lost(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(session) = self.session.take() {
            session.stop_autosave();
        }
        // nothing they show can be drawn (and with the screen gone this happens once)
        self.projection = None;
        self.screen = None;
        // as a backend starts, or a canvas first draws on it, that counts against the backend
        if let Some(tried) = startup::device_lost() {
            log::warn!("the graphics device stopped as this backend started: starting again on the next");
            if !startup::start_on_next(tried) {
                startup::stopped("the graphics device stopped, and it couldn't start itself again");
            }
        } else {
            files::tell("The graphics device stopped", "Sumi starts again, with the artwork as it was last saved.");
            startup::start_again(None);
        }
        event_loop.exit();
    }

    /// The canvases' pipelines are made, `fine` without a GPU error. A backend that fails on them
    /// gives way to the next: the app starts again on it while nothing is open or being read
    /// (else the next start takes it), unless it is the last there is (then kept as it is).
    fn canvases_made(&mut self, fine: bool, event_loop: &ActiveEventLoop) {
        let Some((tried, last)) = self.screen.as_ref().map(|s| (s.tried, s.last)) else { return };
        startup::gpu_prepared(fine || last);
        if fine || last {
            return;
        }
        let busy = self.session.is_some()
            || self.reading_artwork.is_some()
            || self.reading_photo.is_some()
            || self.importing.is_some()
            || files::still_writing();
        if busy || !startup::kept() {
            log::warn!("the canvases' pipelines failed on this graphics backend: the next start takes the next");
            return;
        }
        log::warn!("the canvases' pipelines failed on this graphics backend: starting again on the next");
        self.screen = None;
        self.closed = true;
        if !startup::start_again(Some(tried)) {
            startup::stopped("its pipelines failed on this graphics backend, and it couldn't start itself again");
        }
        event_loop.exit();
    }

    /// The stack the open artwork is in (its folder in the gallery's), none at the top.
    fn artwork_folder(&self) -> Option<String> {
        let folder = self.artwork.as_deref().and_then(|d| std::path::Path::new(d).parent());
        folder.map(|f| f.to_string_lossy().into_owned()).filter(|f| *f != self.gallery.store.root())
    }

    /// The window goes from the screen while the artwork open is still being made (its canvas
    /// waits for the canvases' pipelines: a minute or more on a slow GPU's shader compiler), as
    /// keeping it waits for that: no window stands still meanwhile. True if it went.
    fn hide_while_opening(&self) -> bool {
        let waits = self.opening.as_ref().is_some_and(|(_, made)| !made.is_finished());
        if waits && let Some(screen) = &self.screen {
            log::info!(
                "closing while a canvas is still being made: the window goes, the artwork is kept once it is made"
            );
            screen.window.set_visible(false);
        }
        waits
    }

    fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else { return };
        if self.recovery_write.as_ref().is_some_and(|(rid, _, _)| *rid == id) {
            self.finish_recovery();
        }
        let is_active = self.active_tab == Some(idx);
        if is_active {
            self.sync_active_tab_from_ui();
            if let Some(session) = self.session.clone() {
                session.set_tracking(false);
                self.ui.closing(&session);
            }
        }
        let Some(tab) = self.tabs.get(idx) else { return };
        tab.session.stop_autosave();
        if is_active && let Some((_, made)) = self.opening.take() {
            let _ = made.join();
        }
        files::keep_brushes(&tab.session);
        let (brush, mask) = self.ui.colours.brush_and_mask();
        files::keep_colours(brush, mask);
        if let Err(e) = tab.session.save(tab.artwork_dir.clone()) {
            files::tell("Can't keep the artwork", &e.to_string());
            if is_active {
                tab.session.set_tracking(true);
            }
            Arc::clone(&tab.session).start_autosave(tab.artwork_dir.clone());
            return;
        }
        autosave::remove_recovery(tab.id);
        tab.session.release_canvas();
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = None;
            self.session = None;
            self.artwork = None;
            self.ui.tabs.clear();
            self.gallery.refresh();
            self.refresh_gallery_recoveries();
            if let Some(screen) = &self.screen {
                screen.window.request_redraw();
            }
        } else if is_active {
            let next = idx.min(self.tabs.len() - 1);
            self.active_tab = None;
            self.session = None;
            self.switch_to_tab(next);
        } else {
            if let Some(active) = self.active_tab.as_mut()
                && idx < *active
            {
                *active -= 1;
            }
            self.sync_ui_tabs();
        }
    }

    fn close_all_tabs(&mut self) -> bool {
        self.sync_active_tab_from_ui();
        self.finish_recovery();
        if let Some((_, made)) = self.opening.take() {
            let _ = made.join();
        }
        if let Some(session) = self.session.clone() {
            session.set_tracking(false);
            self.ui.closing(&session);
        }
        files::keep_colours(self.ui.colours.brush_and_mask().0, self.ui.colours.brush_and_mask().1);
        for (idx, tab) in self.tabs.iter().enumerate() {
            tab.session.stop_autosave();
            files::keep_brushes(&tab.session);
            if let Err(e) = tab.session.save(tab.artwork_dir.clone()) {
                files::tell("Can't keep the artwork", &e.to_string());
                for prev in self.tabs.iter().take(idx + 1) {
                    Arc::clone(&prev.session).start_autosave(prev.artwork_dir.clone());
                }
                if let Some(active) = &self.session {
                    let minimised = self.screen.as_ref().is_some_and(Screen::minimised);
                    active.set_tracking(!minimised);
                }
                return false;
            }
            autosave::remove_recovery(tab.id);
            tab.session.release_canvas();
        }
        true
    }

    /// Saves the artwork open into its folder in the gallery (and the brushes as it left them);
    /// false if it couldn't be.
    fn keep_artwork(&mut self) -> bool {
        let (Some(session), Some(dir)) = (self.session.clone(), self.artwork.clone()) else { return true };
        // its canvas made first (it is being made on a thread of its own), so the save has its picture
        if let Some((_, made)) = self.opening.take() {
            let _ = made.join();
        }
        files::keep_brushes(&session);
        let (brush, mask) = self.ui.colours.brush_and_mask();
        files::keep_colours(brush, mask);
        let edits = session.edits();
        match session.save(dir) {
            Ok(()) => {
                // Only clear dirty/recovery when no external `.sumi` path is attached; external
                // saves clear those once `files::save_at` succeeds in `poll_saves`.
                let external = self.active_tab.and_then(|i| self.tabs.get(i)).is_some_and(|t| t.path.is_some());
                if !external {
                    self.ui.saved_edits = edits;
                    if let Some(active) = self.active_tab.and_then(|i| self.tabs.get_mut(i)) {
                        active.saved_edits = edits;
                        autosave::remove_recovery(active.id);
                        active.has_recovery = false;
                    }
                }
                true
            }
            Err(e) => {
                files::tell("Can't keep the artwork", &e.to_string());
                false
            }
        }
    }

    fn act(&mut self, action: Action, session: &Arc<CanvasSession>) {
        // Keyboard shortcuts must not switch artworks or queue exports behind
        // an in-window file chooser while its original session is selected.
        if file_chooser::busy() {
            log::debug!("ignoring action while a file chooser is open");
            return;
        }
        let opened = match action {
            Action::Gallery => {
                self.sync_active_tab_from_ui();
                self.finish_recovery();
                if self.keep_artwork() {
                    session.set_tracking(false);
                    self.ui.closing(session);
                    // Pause background autosave across all tabs while the Gallery is shown so
                    // Gallery deletes/stacks/moves on disk never race with autosave threads.
                    // Ensure newly created/imported tabs with no artwork.json on disk are written
                    // too so `reconcile_open_tabs` never mistakes them for deleted artworks.
                    for tab in &self.tabs {
                        tab.session.stop_autosave();
                        let edits = tab.session.edits();
                        let on_disk = std::path::Path::new(&tab.artwork_dir).join("artwork.json").is_file();
                        let saved = on_disk && (edits == tab.saved_edits || tab.session.edits_saved() == Some(edits));
                        if !saved && let Err(e) = tab.session.save(tab.artwork_dir.clone()) {
                            files::tell("Can't keep an open tab", &e.to_string());
                        }
                        tab.session.trim_memory();
                    }
                    // the gallery zooms out of the artwork's picture
                    if let (Some(dir), Some(screen)) = (&self.artwork, &self.screen)
                        && let Some(cell) = self.gallery.picture_of(dir)
                    {
                        self.zoom = Some(zoom::Zoom::closing(screen.egui.egui_ctx(), session, cell));
                    }
                    self.active_tab = None;
                    self.session = None;
                    self.artwork = None;
                    self.gallery.refresh();
                    self.refresh_gallery_recoveries();
                    if let Some(screen) = &self.screen {
                        screen.window.request_redraw();
                    }
                }
                None
            }
            // a new artwork the size of this one beside it in the gallery, opened as a new tab
            Action::New => {
                self.sync_active_tab_from_ui();
                let info = session.info();
                let dir = self.gallery.store.new_folder(self.artwork_folder());
                self.open_artwork(CanvasSession::new(info.width, info.height), dir);
                self.ui.started_new();
                None
            }
            Action::SwitchTab(id) => {
                if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
                    self.switch_to_tab(idx);
                }
                None
            }
            Action::CloseTab(id) => {
                self.close_tab(id);
                None
            }
            Action::NextTab => {
                if self.tabs.len() > 1
                    && let Some(idx) = self.active_tab
                {
                    let next = (idx + 1) % self.tabs.len();
                    self.switch_to_tab(next);
                }
                None
            }
            Action::PrevTab => {
                if self.tabs.len() > 1
                    && let Some(idx) = self.active_tab
                {
                    let prev = (idx + self.tabs.len() - 1) % self.tabs.len();
                    self.switch_to_tab(prev);
                }
                None
            }
            // one picked, beside it: read on a thread of its own as the gallery's Import does (a
            // big file takes seconds), this one open meanwhile and kept as that one opens
            Action::Open => {
                let folder = self.artwork_folder();
                if cfg!(target_os = "linux") {
                    self.file_picker =
                        Some((gallery_file_picker::Picker::new(gallery_file_picker::Kind::Artwork), folder));
                    if let Some(screen) = &self.screen {
                        screen.window.request_redraw();
                    }
                } else if let Some(paths) = files::pick_artwork_files(&[]) {
                    self.queue_open_artworks(paths, folder);
                }
                None
            }
            Action::Save => {
                if self.keep_artwork()
                    && let Some(path) = self.ui.path.clone()
                    && !self.ui.saving_for(session)
                {
                    files::save_at(session, &mut self.ui, path);
                }
                None
            }
            Action::SaveAs => {
                if self.ui.saving_for(session) {
                    return;
                }
                if cfg!(target_os = "linux") && self.destination.is_none() && !file_chooser::busy() {
                    let name = files::export_suggested_name(session.name(), files::Format::Sumi);
                    self.destination = Some(AwaitingDestination {
                        response: Some(file_chooser::save("Save Sumi artwork", "sumi", &name)),
                        action: DestinationAction::SaveAs,
                        source: Some(Arc::clone(session)),
                    });
                } else if !cfg!(target_os = "linux") {
                    files::save(session, &mut self.ui, true);
                }
                None
            }
            Action::Export(format, pdf_quality) => {
                if cfg!(target_os = "linux")
                    && !self.ui.export_card.busy()
                    && self.destination.is_none()
                    && !file_chooser::busy()
                {
                    let response = if matches!(
                        format,
                        files::Format::LayerPngs | files::Format::ChosenLayerPngs | files::Format::ModelTextures
                    ) {
                        file_chooser::folder("Choose folder for exported images")
                    } else {
                        let name = files::export_suggested_name(session.name(), format);
                        file_chooser::save(&format!("Export {}", format.name()), format.extension(), &name)
                    };
                    self.destination = Some(AwaitingDestination {
                        response: Some(response),
                        action: DestinationAction::Export(format, pdf_quality),
                        source: Some(Arc::clone(session)),
                    });
                } else if !cfg!(target_os = "linux") {
                    files::export(
                        session,
                        format,
                        self.ui.artwork_dir.as_deref(),
                        pdf_quality,
                        &mut self.ui.export_card,
                    );
                }
                None
            }
            Action::PluginExport(i) => {
                if let Some(export) = session.plugin_exports().into_iter().nth(usize::from(i)) {
                    if cfg!(target_os = "linux")
                        && !self.ui.export_card.busy()
                        && self.destination.is_none()
                        && !file_chooser::busy()
                    {
                        let extension = export.extension;
                        let name = format!("{}.{}", sumi_core::export_file_name(session.name(), false), extension);
                        self.destination = Some(AwaitingDestination {
                            response: Some(file_chooser::save(&format!("Export {}", export.label), &extension, &name)),
                            action: DestinationAction::PluginExport(export.key),
                            source: Some(Arc::clone(session)),
                        });
                    } else if !cfg!(target_os = "linux") {
                        files::export_plugin(session, &export.key, &mut self.ui.export_card);
                    }
                }
                None
            }
        };
        if let Some(session) = opened {
            self.show(session);
        }
        if self.destination.is_some()
            && file_chooser::busy()
            && let Some(screen) = &self.screen
        {
            // The action is processed *after* this frame's egui pass. Without
            // this wakeup the queued chooser can remain invisible until an
            // unrelated pointer or window event arrives.
            screen.window.request_redraw();
        }
    }
}

/// Reconciles in-memory `OpenTab` entries against Gallery renames, stack/unstack moves, and
/// deletions performed while the Gallery is active, returning removed tab IDs whose recovery
/// snapshots should also be cleared.
fn reconcile_open_tabs(
    tabs: &mut Vec<OpenTab>,
    all_entries: Option<&[sumi_core::GalleryEntry]>,
    renamed: Vec<(String, String)>,
) -> Vec<u64> {
    for (dir, new_name) in renamed {
        if let Some(tab) = tabs.iter_mut().find(|t| t.artwork_dir == dir) {
            let _ = tab.session.set_name(new_name);
        }
    }
    let Some(entries) = all_entries else {
        return Vec::new();
    };
    let mut exact_dirs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut by_leaf: std::collections::HashMap<std::ffi::OsString, String> = std::collections::HashMap::new();
    let mut record = |dir: &str| {
        exact_dirs.insert(dir.to_owned());
        if let Some(leaf) = std::path::Path::new(dir).file_name() {
            by_leaf.insert(leaf.to_os_string(), dir.to_owned());
        }
    };
    for entry in entries {
        match entry {
            sumi_core::GalleryEntry::Artwork { artwork } => record(&artwork.dir),
            sumi_core::GalleryEntry::Stack { artworks, .. } => {
                for artwork in artworks {
                    record(&artwork.dir);
                }
            }
        }
    }
    let mut removed = Vec::new();
    tabs.retain_mut(|tab| {
        if exact_dirs.contains(tab.artwork_dir.as_str()) {
            return true;
        }
        if let Some(leaf) = std::path::Path::new(&tab.artwork_dir).file_name()
            && let Some(moved) = by_leaf.get(leaf)
        {
            tab.artwork_dir = moved.clone();
            return true;
        }
        tab.session.stop_autosave();
        tab.session.release_canvas();
        removed.push(tab.id);
        false
    });
    removed
}

/// The time between the screen's refreshes (a 60 Hz screen's when it can't be told).
fn frame_gap(window: &Window) -> Duration {
    let millihertz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).filter(|&m| m > 0);
    Duration::from_secs_f64(1000.0 / f64::from(millihertz.unwrap_or(60_000)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn gallery_autosave_keeps_an_external_document_dirty() {
        let id = super::autosave::next_session_id();
        let dir = std::env::temp_dir().join(format!("sumi-external-tab-{id:016x}"));
        let session = sumi_core::CanvasSession::new(32, 32);
        let saved_edits = session.edits();
        session.add_layer();
        let edits = session.edits();
        assert_ne!(edits, saved_edits);
        let artwork_dir = dir.to_string_lossy().into_owned();
        session.save(artwork_dir.clone()).unwrap();
        assert_eq!(session.edits_saved(), Some(edits));
        let mut tab = super::OpenTab {
            id,
            session,
            artwork_dir,
            path: Some(dir.join("external.sumi")),
            saved_edits,
            last_recovery_edits: saved_edits,
            last_recovery_at: std::time::Instant::now(),
            has_recovery: true,
        };
        assert!(!tab.is_saved(edits));
        tab.path = None;
        assert!(tab.is_saved(edits));
        tab.path = Some(dir.join("external.sumi"));
        tab.saved_edits = edits;
        assert!(tab.is_saved(edits));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_queue_survives_a_failed_open() {
        use std::collections::VecDeque;
        use std::path::PathBuf;
        let rest: VecDeque<(Vec<PathBuf>, Option<u64>)> =
            vec![(vec![PathBuf::from("b.sumi")], Some(42)), (vec![PathBuf::from("c.sumi")], None)].into();
        // this is what `imported()` calls when leaving the open artwork fails
        let next = super::Importing::after_failed_open(rest, Some("folder".into()))
            .expect("the queue still has artworks to read");
        assert_eq!(next.folder.as_deref(), Some("folder"));
        assert_eq!(next.recovery_id, Some(42));
        assert_eq!(next.rest.len(), 1);
        assert_eq!(next.rest[0].0, vec![PathBuf::from("c.sumi")]);
    }

    #[test]
    fn reconcile_open_tabs_updates_stacked_paths_renames_and_evicts_deleted() {
        use std::time::Instant;
        let make_tab = |id: u64, dir: &str| super::OpenTab {
            id,
            session: sumi_core::CanvasSession::new(32, 32),
            artwork_dir: dir.to_owned(),
            path: None,
            saved_edits: 0,
            last_recovery_edits: 0,
            last_recovery_at: Instant::now(),
            has_recovery: false,
        };
        let mut tabs = vec![make_tab(1, "/root/art-a"), make_tab(2, "/root/art-b"), make_tab(3, "/root/art-deleted")];
        let entries = vec![
            sumi_core::GalleryEntry::Artwork {
                artwork: sumi_core::GalleryArtwork {
                    dir: "/root/art-a".to_owned(),
                    name: "Renamed A".to_owned(),
                    modified_ms: 0,
                    width: 32,
                    height: 32,
                },
            },
            sumi_core::GalleryEntry::Stack {
                dir: "/root/stack-1".to_owned(),
                name: "Stack".to_owned(),
                artworks: vec![sumi_core::GalleryArtwork {
                    dir: "/root/stack-1/art-b".to_owned(),
                    name: "Art B".to_owned(),
                    modified_ms: 0,
                    width: 32,
                    height: 32,
                }],
            },
        ];
        let removed = super::reconcile_open_tabs(
            &mut tabs,
            Some(&entries),
            vec![("/root/art-a".to_owned(), "Renamed A".to_owned())],
        );
        assert_eq!(removed, vec![3]);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].id, 1);
        assert_eq!(tabs[0].session.name(), "Renamed A");
        assert_eq!(tabs[1].id, 2);
        assert_eq!(tabs[1].artwork_dir, "/root/stack-1/art-b");
    }

    #[test]
    fn the_computers_memory_is_read() {
        let total = super::memory_total().expect("the system says how much memory there is");
        assert!(total >= 1 << 30, "{total} bytes");
    }

    #[test]
    fn window_icon_renders_sumi_enso_on_white_rounded_tile() {
        let (w, h, rgba) = super::window_icon_rgba().expect("sumi window icon renders");
        assert_eq!((w, h), (256, 256));
        assert_eq!(rgba.len(), 256 * 256 * 4);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * w + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        // outer corners are transparent so the rounded tile sits cleanly on any taskbar
        assert_eq!(px(0, 0)[3], 0);
        assert_eq!(px(255, 0)[3], 0);
        assert_eq!(px(0, 255)[3], 0);
        assert_eq!(px(255, 255)[3], 0);
        // center of the enso circle is opaque white tile
        assert_eq!(px(128, 128), [255, 255, 255, 255]);
        // dark enso ink stroke pixels are present on the opaque tile
        let ink = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255 && p[0] < 32 && p[1] < 32 && p[2] < 32).count();
        assert!(ink > 1000, "expected dark enso brush stroke pixels, found {ink}");
    }
}
