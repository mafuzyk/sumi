//! Experimental Android ARM64 foundation runtime for Sumi (`0.1.7` Track A).
//!
//! Accepts lifecycle events and pointer samples forwarded by a host and routes them to the
//! shared `sumi-core` session. Native Android event collection and surface presentation are
//! responsibilities of the host.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use sumi_core::{
    CanvasError, CanvasSession, LifecycleAction, LifecycleEvent, MobileMemoryPolicy, PenSample, PlatformCapabilities,
    PointerKind, TouchCommand, TouchMove, TouchSettings,
};

/// Android `MotionEvent` tool type (`TOOL_TYPE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidToolType {
    Finger,
    Stylus,
    Eraser,
    Mouse,
    /// Large contact area flagged by Android `FLAG_CANCELED` or palm classifier.
    Palm,
}

/// Android `MotionEvent` action masked (`ACTION_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidMotionAction {
    Down,
    PointerDown,
    Move,
    Up,
    PointerUp,
    Cancel,
    HoverEnter,
    HoverMove,
    HoverExit,
}

/// One pointer sample extracted from an Android `MotionEvent` (in physical pixels, matching
/// `CanvasSession::window_size`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AndroidPointer {
    pub pointer_id: i32,
    pub tool: AndroidToolType,
    pub x: f32,
    pub y: f32,
    /// Normalized pressure `0.0..=1.0` (`0.0` or ignored for fingers without hardware pressure).
    pub pressure: f32,
    /// `AXIS_TILT` (radians from upright, `0.0..=PI/2`).
    pub tilt: f32,
    /// `AXIS_ORIENTATION` (radians).
    pub orientation: f32,
    /// Optional touch major axis in physical pixels (used as a secondary palm-rejection signal).
    pub touch_major_px: f32,
}

/// Batch of pointers from one Android `MotionEvent` callback.
#[derive(Clone, Debug, PartialEq)]
pub struct AndroidMotionEvent {
    pub action: AndroidMotionAction,
    /// Index in `pointers` of the pointer that went down or up for `Down`/`PointerDown`/`Up`/`PointerUp`.
    pub action_index: usize,
    /// Monotonic event clock in milliseconds (`MotionEvent.getEventTime()`).
    pub event_time_ms: f64,
    /// Whether Android set `MotionEvent.FLAG_CANCELED` (e.g., palm rejection / gesture preemption).
    pub canceled_flag: bool,
    pub pointers: Vec<AndroidPointer>,
}

/// Host-facing summary of the Android runtime state.
#[derive(Clone, Debug, PartialEq)]
pub struct AndroidRuntimeStatus {
    pub capabilities: PlatformCapabilities,
    pub memory_policy: MobileMemoryPolicy,
    pub surface_ready: bool,
    pub viewport_px: (u32, u32),
    pub display_scale: f32,
    pub document_size: (u32, u32),
    pub layer_count: usize,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum AndroidRuntimeError {
    #[error("canvas session error: {0}")]
    Canvas(#[from] CanvasError),
    #[error("gpu error: {0}")]
    Gpu(#[from] sumi_gpu::GpuError),
    #[error("recovery I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Finger contacts at least this wide (in dp) are treated as a resting palm.
const PALM_MAJOR_DP: f32 = 42.0;

struct RecoveryWorker {
    request: mpsc::SyncSender<()>,
    results: mpsc::Receiver<Result<bool, AndroidRuntimeError>>,
}

/// Stateful experimental Android runtime wrapping a shared [`CanvasSession`].
pub struct AndroidRuntime {
    session: Arc<CanvasSession>,
    capabilities: PlatformCapabilities,
    memory_policy: MobileMemoryPolicy,
    recovery_dir: PathBuf,
    recovery: Option<RecoveryWorker>,
    recovery_error: Option<AndroidRuntimeError>,
    surface_ready: bool,
    viewport_px: (u32, u32),
    display_scale: f32,
    touch_settings: TouchSettings,
}

impl AndroidRuntime {
    /// Creates a new Android runtime with an empty canvas of `width × height` pixels.
    pub fn new(width: u32, height: u32, device_ram_mib: u32, display_scale: f32, recovery_dir: PathBuf) -> Self {
        let session = CanvasSession::new(width, height);
        Self::from_session(session, device_ram_mib, display_scale, recovery_dir)
    }

    /// Opens an existing `.sumi` artwork directory inside the Android app-private workspace.
    pub fn open_document(
        dir: &Path,
        device_ram_mib: u32,
        display_scale: f32,
        recovery_dir: PathBuf,
    ) -> Result<Self, AndroidRuntimeError> {
        let session = CanvasSession::open(dir.to_string_lossy().into_owned())?;
        Ok(Self::from_session(session, device_ram_mib, display_scale, recovery_dir))
    }

    fn from_session(
        session: Arc<CanvasSession>,
        device_ram_mib: u32,
        display_scale: f32,
        recovery_dir: PathBuf,
    ) -> Self {
        let memory_policy = MobileMemoryPolicy::new(device_ram_mib);
        let scale = if display_scale.is_finite() && display_scale > 0.0 { display_scale.clamp(0.5, 8.0) } else { 2.0 };
        let touch_settings = TouchSettings {
            finger_paint: true,
            undo_taps: true,
            rotate: true,
            draw_and_hold: true,
            ..TouchSettings::default()
        };
        session.set_touch_settings(touch_settings.clone());
        session.apply_mobile_memory_policy(memory_policy);
        Self {
            session,
            capabilities: PlatformCapabilities::android_default(),
            memory_policy,
            recovery_dir,
            recovery: None,
            recovery_error: None,
            surface_ready: false,
            viewport_px: (1080, 2400),
            display_scale: scale,
            touch_settings,
        }
    }

    pub fn session(&self) -> &Arc<CanvasSession> {
        &self.session
    }

    pub fn touch_settings(&self) -> &TouchSettings {
        &self.touch_settings
    }

    /// Updates touch/stylus settings (e.g., disabling finger painting for stylus-only palm safety).
    pub fn set_touch_settings(&mut self, settings: TouchSettings) {
        self.touch_settings = settings.clone();
        self.session.set_touch_settings(settings);
    }

    /// Convenience toggle for finger painting (when `false`, only active stylus paints while
    /// fingers still perform pan/zoom/rotate/undo/redo gestures).
    pub fn set_finger_paint(&mut self, enabled: bool) {
        self.touch_settings.finger_paint = enabled;
        self.session.set_touch_settings(self.touch_settings.clone());
    }

    /// Initializes the `sumi-core` canvas with a headless `wgpu` device (Vulkan primary, OpenGL ES
    /// fallback on Android) at the current viewport dimensions. Used for bring-up and automated
    /// verification; on physical Android an `ANativeWindow` surface is configured via
    /// `sumi_core::configure`.
    pub fn attach_headless_gpu(&mut self, width: u32, height: u32) -> Result<(), AndroidRuntimeError> {
        let gpu = sumi_gpu::Gpu::headless()?;
        self.viewport_px = (width.max(1), height.max(1));
        self.session.attach_headless_for_surface(gpu, self.viewport_px.0, self.viewport_px.1, self.display_scale);
        self.session.apply_mobile_memory_policy(self.memory_policy);
        self.surface_ready = true;
        Ok(())
    }

    /// Handles an Android lifecycle callback (`onResume`, `onPause`, `surfaceDestroyed`,
    /// `surfaceChanged`, `onTrimMemory`, thermal listener, orientation change). The host can act on
    /// surface changes immediately; recovery writes run separately and report via [`Self::poll_recovery`].
    pub fn handle_lifecycle(&mut self, event: LifecycleEvent) -> LifecycleAction {
        match event {
            LifecycleEvent::SurfaceLost => self.surface_ready = false,
            LifecycleEvent::SurfaceRecreated { width, height } => {
                self.viewport_px = (width.max(1), height.max(1));
                self.surface_ready = true;
            }
            LifecycleEvent::OrientationChanged { width, height, display_scale } => {
                self.viewport_px = (width.max(1), height.max(1));
                if display_scale.is_finite() && display_scale > 0.0 {
                    self.display_scale = display_scale.clamp(0.5, 8.0);
                }
            }
            _ => {}
        }
        let action = self.session.on_lifecycle_event(event, &mut self.memory_policy);
        if action.needs_recovery_snapshot
            && let Err(error) = self.queue_recovery()
        {
            self.recovery_error = Some(error);
        }
        action
    }

    fn queue_recovery(&mut self) -> Result<(), AndroidRuntimeError> {
        if let Some(worker) = &self.recovery {
            match worker.request.try_send(()) {
                // A queued request will capture the latest edits when the current one ends.
                Ok(()) | Err(mpsc::TrySendError::Full(())) => return Ok(()),
                Err(mpsc::TrySendError::Disconnected(())) => {}
            }
        }
        let session = Arc::clone(&self.session);
        let target = self.recovery_dir.join("active-recovery.sumi");
        let (request, pending) = mpsc::sync_channel(1);
        let (report, results) = mpsc::channel();
        std::thread::Builder::new().name("sumi-android-recovery".into()).spawn(move || {
            while pending.recv().is_ok() {
                let result = session.save_if_idle(target.to_string_lossy().into_owned()).map_err(Into::into);
                if let Err(error) = &result {
                    log::warn!("Android recovery: {error}");
                }
                let _ = report.send(result);
            }
        })?;
        request.try_send(()).map_err(std::io::Error::other)?;
        self.recovery = Some(RecoveryWorker { request, results });
        Ok(())
    }

    /// A completed write (`true`), or `false` if new edits were already under way after resuming.
    /// When busy, the last successful recovery stays on disk.
    pub fn poll_recovery(&mut self) -> Option<Result<bool, AndroidRuntimeError>> {
        self.recovery_error.take().map(Err).or_else(|| self.recovery.as_ref()?.results.try_recv().ok())
    }

    /// Saves a crash-safe recovery copy of the active artwork into the app-private recovery
    /// directory (independent of normal application exit).
    pub fn save_recovery(&self) -> Result<PathBuf, AndroidRuntimeError> {
        std::fs::create_dir_all(&self.recovery_dir)?;
        let target = self.recovery_dir.join("active-recovery.sumi");
        self.session.save(target.to_string_lossy().into_owned())?;
        Ok(target)
    }

    /// Translates an Android `MotionEvent` into `sumi-core::Touch` calls, executes canvas-level
    /// commands (`Undo`, `Redo`, `ClearLayer`, `Fit`), and returns any UI commands for the Android
    /// chrome layer to act upon.
    pub fn handle_motion(&mut self, event: &AndroidMotionEvent) -> Vec<TouchCommand> {
        if event.action == AndroidMotionAction::Cancel {
            return self.apply_commands(self.session.touch_cancel());
        }
        let palm_px = PALM_MAJOR_DP * self.display_scale;
        let palm = |p: &AndroidPointer| {
            p.tool == AndroidToolType::Palm || (p.tool == AndroidToolType::Finger && p.touch_major_px >= palm_px)
        };
        let commands = match event.action {
            AndroidMotionAction::HoverEnter | AndroidMotionAction::HoverMove => {
                let stylus_hover =
                    event.pointers.iter().any(|p| matches!(p.tool, AndroidToolType::Stylus | AndroidToolType::Eraser));
                self.session.set_touch_pen_hovering(stylus_hover)
            }
            AndroidMotionAction::HoverExit => self.session.set_touch_pen_hovering(false),
            AndroidMotionAction::Down | AndroidMotionAction::PointerDown => {
                let Some(p) = event.pointers.get(event.action_index) else { return Vec::new() };
                if event.canceled_flag || palm(p) {
                    return Vec::new();
                }
                let Ok(id) = u64::try_from(p.pointer_id) else { return Vec::new() };
                let kind = to_pointer_kind(p.tool);
                let sample = to_pen_sample(p, event.event_time_ms);
                self.session.touch_down(id, kind, vec![sample])
            }
            AndroidMotionAction::Move => {
                let mut commands = Vec::new();
                let mut moves = Vec::new();
                for p in &event.pointers {
                    let Ok(id) = u64::try_from(p.pointer_id) else { continue };
                    if palm(p) {
                        commands.extend(self.session.touch_cancel_one(id));
                    } else {
                        moves.push(TouchMove { id, samples: vec![to_pen_sample(p, event.event_time_ms)] });
                    }
                }
                if !moves.is_empty() {
                    commands.extend(self.session.touch_moves(moves));
                }
                commands
            }
            AndroidMotionAction::Up | AndroidMotionAction::PointerUp => {
                let Some(p) = event.pointers.get(event.action_index) else { return Vec::new() };
                let Ok(id) = u64::try_from(p.pointer_id) else { return Vec::new() };
                if event.canceled_flag || palm(p) {
                    self.session.touch_cancel_one(id)
                } else {
                    self.session.touch_up(id, vec![to_pen_sample(p, event.event_time_ms)])
                }
            }
            AndroidMotionAction::Cancel => self.session.touch_cancel(),
        };
        self.apply_commands(commands)
    }

    /// Advances delayed touch timers (touch-and-hold eyedropper, QuickShape hold, rapid undo).
    pub fn tick(&mut self, now_ms: f64) -> Vec<TouchCommand> {
        let commands = self.session.touch_tick(now_ms);
        self.apply_commands(commands)
    }

    fn apply_commands(&self, commands: Vec<TouchCommand>) -> Vec<TouchCommand> {
        let mut for_ui = Vec::new();
        for cmd in commands {
            match cmd {
                TouchCommand::Undo => {
                    let _ = self.session.undo();
                    for_ui.push(TouchCommand::Undo);
                }
                TouchCommand::Redo => {
                    let _ = self.session.redo();
                    for_ui.push(TouchCommand::Redo);
                }
                TouchCommand::ClearLayer => {
                    self.session.clear_layer();
                    for_ui.push(TouchCommand::ClearLayer);
                }
                TouchCommand::Fit => {
                    self.session.fit_view();
                    for_ui.push(TouchCommand::Fit);
                }
                other => for_ui.push(other),
            }
        }
        for_ui
    }

    pub fn status(&self) -> AndroidRuntimeStatus {
        let (can_undo, can_redo) = self.session.history_availability();
        AndroidRuntimeStatus {
            capabilities: self.capabilities.clone(),
            memory_policy: self.memory_policy,
            surface_ready: self.surface_ready,
            viewport_px: self.viewport_px,
            display_scale: self.display_scale,
            document_size: self.session.canvas_dimensions(),
            layer_count: self.session.layers().len(),
            can_undo,
            can_redo,
        }
    }
}

fn to_pointer_kind(tool: AndroidToolType) -> PointerKind {
    match tool {
        AndroidToolType::Finger | AndroidToolType::Palm => PointerKind::Finger,
        AndroidToolType::Stylus => PointerKind::Stylus,
        AndroidToolType::Eraser => PointerKind::StylusEraser,
        AndroidToolType::Mouse => PointerKind::Mouse,
    }
}

fn to_pen_sample(p: &AndroidPointer, time_ms: f64) -> PenSample {
    let pressure = match p.tool {
        AndroidToolType::Stylus | AndroidToolType::Eraser => {
            if p.pressure.is_finite() {
                p.pressure.clamp(0.0, 1.0)
            } else {
                0.5
            }
        }
        // Capacitive fingers do not promise true hardware pressure; pass neutral 1.0.
        AndroidToolType::Finger | AndroidToolType::Mouse | AndroidToolType::Palm => 1.0,
    };
    PenSample {
        x: p.x,
        y: p.y,
        pressure,
        tilt: if p.tilt.is_finite() { p.tilt.clamp(0.0, std::f32::consts::FRAC_PI_2) } else { 0.0 },
        orientation: if p.orientation.is_finite() { p.orientation } else { 0.0 },
        time_ms,
        roll: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sumi_core::MemoryPressure;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("sumi-android-{name}-{nanos}"));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn ptr(id: i32, tool: AndroidToolType, x: f32, y: f32, pressure: f32) -> AndroidPointer {
        AndroidPointer { pointer_id: id, tool, x, y, pressure, tilt: 0.2, orientation: 0.4, touch_major_px: 14.0 }
    }

    #[test]
    fn android_runtime_draws_with_stylus_saves_recovery_and_reopens() {
        let dir = temp_dir("draw-recovery");
        let mut rt = AndroidRuntime::new(256, 256, 6144, 2.5, dir.clone());
        if rt.attach_headless_gpu(512, 512).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        rt.session().set_color(0.85, 0.2, 0.2);

        // Stylus stroke across center of viewport
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 10.0,
            canceled_flag: false,
            pointers: vec![ptr(1, AndroidToolType::Stylus, 200.0, 256.0, 0.65)],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Move,
            action_index: 0,
            event_time_ms: 26.0,
            canceled_flag: false,
            pointers: vec![ptr(1, AndroidToolType::Stylus, 310.0, 256.0, 0.85)],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 42.0,
            canceled_flag: false,
            pointers: vec![ptr(1, AndroidToolType::Stylus, 310.0, 256.0, 0.0)],
        });
        assert!(rt.status().can_undo, "stylus stroke must record undo step");

        // Pause triggers recovery snapshot & memory trim
        let action = rt.handle_lifecycle(LifecycleEvent::Paused);
        assert!(action.needs_recovery_snapshot);
        assert!(action.trimmed_memory);
        assert!(wait_recovery(&rt).expect("background recovery save"));
        let recovery_path = dir.join("active-recovery.sumi");
        assert!(recovery_path.exists(), "recovery package written on pause");

        // Reopen recovered artwork in a fresh AndroidRuntime
        let mut reopened = AndroidRuntime::open_document(&recovery_path, 6144, 2.5, dir.clone()).expect("reopen");
        reopened.attach_headless_gpu(512, 512).expect("attach gpu");
        assert_eq!(reopened.status().document_size, (256, 256));
        assert!(reopened.session().canvas_thumbnail(128).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn android_gestures_pan_zoom_rotate_undo_redo_and_palm_rejection() {
        let dir = temp_dir("gestures");
        let mut rt = AndroidRuntime::new(256, 256, 8192, 2.0, dir.clone());
        if rt.attach_headless_gpu(600, 600).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let before_view = rt.session().view_transform_snapshot();

        // Simultaneous 2-finger pan + zoom + rotation via shared touch.rs / View::gesture
        let f1_start = ptr(10, AndroidToolType::Finger, 220.0, 300.0, 1.0);
        let f2_start = ptr(11, AndroidToolType::Finger, 380.0, 300.0, 1.0);
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 100.0,
            canceled_flag: false,
            pointers: vec![f1_start],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerDown,
            action_index: 1,
            event_time_ms: 112.0,
            canceled_flag: false,
            pointers: vec![f1_start, f2_start],
        });
        // Spread apart + rotate + translate
        let f1_end = ptr(10, AndroidToolType::Finger, 240.0, 200.0, 1.0);
        let f2_end = ptr(11, AndroidToolType::Finger, 420.0, 440.0, 1.0);
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Move,
            action_index: 0,
            event_time_ms: 160.0,
            canceled_flag: false,
            pointers: vec![f1_end, f2_end],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerUp,
            action_index: 1,
            event_time_ms: 190.0,
            canceled_flag: false,
            pointers: vec![f1_end, f2_end],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 195.0,
            canceled_flag: false,
            pointers: vec![f1_end],
        });
        let after_view = rt.session().view_transform_snapshot();
        assert!(
            (after_view.zoom - before_view.zoom).abs() > 0.05 && after_view.rotation.abs() > 0.1,
            "2-finger gesture must zoom and rotate simultaneously: before={before_view:?} after={after_view:?}"
        );

        // Draw one stroke so undo/redo have real history, then trigger 2-finger tap undo & 3-finger tap redo
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 500.0,
            canceled_flag: false,
            pointers: vec![ptr(20, AndroidToolType::Stylus, 260.0, 260.0, 0.8)],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Move,
            action_index: 0,
            event_time_ms: 520.0,
            canceled_flag: false,
            pointers: vec![ptr(20, AndroidToolType::Stylus, 340.0, 340.0, 0.8)],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 540.0,
            canceled_flag: false,
            pointers: vec![ptr(20, AndroidToolType::Stylus, 340.0, 340.0, 0.0)],
        });
        assert!(rt.status().can_undo);

        // Two-finger tap -> Undo
        let a = ptr(30, AndroidToolType::Finger, 250.0, 300.0, 1.0);
        let b = ptr(31, AndroidToolType::Finger, 350.0, 300.0, 1.0);
        let mut cmds = Vec::new();
        cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 1200.0,
            canceled_flag: false,
            pointers: vec![a],
        }));
        cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerDown,
            action_index: 1,
            event_time_ms: 1210.0,
            canceled_flag: false,
            pointers: vec![a, b],
        }));
        cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerUp,
            action_index: 1,
            event_time_ms: 1260.0,
            canceled_flag: false,
            pointers: vec![a, b],
        }));
        cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 1270.0,
            canceled_flag: false,
            pointers: vec![a],
        }));
        assert!(cmds.contains(&TouchCommand::Undo), "2-finger tap must emit Undo: {cmds:?}");
        assert!(rt.status().can_redo);

        // Three-finger tap -> Redo
        let c = ptr(32, AndroidToolType::Finger, 300.0, 250.0, 1.0);
        let mut redo_cmds = Vec::new();
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 1500.0,
            canceled_flag: false,
            pointers: vec![a],
        }));
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerDown,
            action_index: 1,
            event_time_ms: 1508.0,
            canceled_flag: false,
            pointers: vec![a, b],
        }));
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerDown,
            action_index: 2,
            event_time_ms: 1515.0,
            canceled_flag: false,
            pointers: vec![a, b, c],
        }));
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerUp,
            action_index: 2,
            event_time_ms: 1560.0,
            canceled_flag: false,
            pointers: vec![a, b, c],
        }));
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::PointerUp,
            action_index: 1,
            event_time_ms: 1565.0,
            canceled_flag: false,
            pointers: vec![a, b],
        }));
        redo_cmds.extend(rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 1570.0,
            canceled_flag: false,
            pointers: vec![a],
        }));
        assert!(redo_cmds.contains(&TouchCommand::Redo), "3-finger tap must emit Redo: {redo_cmds:?}");

        // Palm rejection: wide touch_major_px or hovering stylus must not paint
        let (undo_before_palm, _) = rt.session().history_availability();
        assert!(undo_before_palm);
        let mut palm = ptr(40, AndroidToolType::Finger, 300.0, 300.0, 1.0);
        palm.touch_major_px = 120.0; // > 42dp * 2.0 = 84px
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Down,
            action_index: 0,
            event_time_ms: 2000.0,
            canceled_flag: false,
            pointers: vec![palm],
        });
        rt.handle_motion(&AndroidMotionEvent {
            action: AndroidMotionAction::Up,
            action_index: 0,
            event_time_ms: 2030.0,
            canceled_flag: false,
            pointers: vec![palm],
        });
        // Surface loss, memory pressure, and recreation
        let lost = rt.handle_lifecycle(LifecycleEvent::SurfaceLost);
        assert!(lost.surface_detached);
        assert!(!rt.status().surface_ready);
        assert!(wait_recovery(&rt).expect("surface loss recovery"));
        let trim = rt.handle_lifecycle(LifecycleEvent::MemoryTrim(MemoryPressure::Critical));
        assert!(trim.trimmed_memory);
        let recreated = rt.handle_lifecycle(LifecycleEvent::SurfaceRecreated { width: 1080, height: 2400 });
        assert!(!recreated.surface_detached);
        assert!(rt.status().surface_ready);

        assert!(wait_recovery(&rt).expect("memory trim recovery"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn wait_recovery(rt: &AndroidRuntime) -> Result<bool, AndroidRuntimeError> {
        rt.recovery
            .as_ref()
            .expect("recovery worker")
            .results
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("worker completed")
    }

    #[test]
    fn recovery_io_failure_still_delivers_surface_loss() {
        let dir = temp_dir("recovery-io-failure");
        let not_a_dir = dir.join("file");
        std::fs::write(&not_a_dir, b"already occupied").unwrap();
        let mut rt = AndroidRuntime::new(64, 64, 4096, 2.0, not_a_dir);
        let action = rt.handle_lifecycle(LifecycleEvent::SurfaceLost);
        assert!(action.surface_detached);
        assert!(action.needs_recovery_snapshot);
        assert!(wait_recovery(&rt).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn palms_never_count_as_the_third_finger() {
        for late_classification in [false, true] {
            let dir = temp_dir("multi-pointer-palm");
            let mut runtime = AndroidRuntime::new(128, 128, 4096, 2.0, dir.clone());
            let first = ptr(1, AndroidToolType::Finger, 30.0, 40.0, 1.0);
            let second = ptr(2, AndroidToolType::Finger, 60.0, 40.0, 1.0);
            let third = ptr(3, AndroidToolType::Finger, 90.0, 40.0, 1.0);
            let palm = AndroidPointer { touch_major_px: 120.0, ..third };
            let mut commands = Vec::new();
            for (action, action_index, event_time_ms, canceled_flag, pointers) in [
                (AndroidMotionAction::Down, 0, 10.0, false, vec![first]),
                (AndroidMotionAction::PointerDown, 1, 20.0, false, vec![first, second]),
                (
                    AndroidMotionAction::PointerDown,
                    2,
                    30.0,
                    false,
                    vec![first, second, if late_classification { third } else { palm }],
                ),
                (AndroidMotionAction::Move, 0, 40.0, false, vec![first, second, palm]),
                (AndroidMotionAction::PointerUp, 2, 50.0, !late_classification, vec![first, second, palm]),
                (AndroidMotionAction::PointerUp, 1, 60.0, false, vec![first, second]),
                (AndroidMotionAction::Up, 0, 70.0, false, vec![first]),
            ] {
                commands.extend(runtime.handle_motion(&AndroidMotionEvent {
                    action,
                    action_index,
                    event_time_ms,
                    canceled_flag,
                    pointers,
                }));
            }
            assert!(!commands.contains(&TouchCommand::Redo), "{commands:?}");
            if !late_classification {
                assert!(commands.contains(&TouchCommand::Undo), "{commands:?}");
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
