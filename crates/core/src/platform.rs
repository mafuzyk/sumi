//! Platform-service boundaries, mobile memory policy, and lifecycle handling shared across
//! desktop and Android hosts without coupling `sumi-core` to any UI framework.

use crate::CanvasSession;

/// Host OS class running `sumi-core`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformKind {
    Desktop,
    Android,
}

/// How the host exposes artwork storage and document import/export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {
    /// Direct POSIX/Win32 filesystem paths (desktop).
    DirectFilesystem,
    /// App-private internal storage for active workspaces + Storage Access Framework (SAF) URIs
    /// for user-facing import/export (Android 10+ / API 29+).
    ScopedAndSaf,
}

/// Video/timelapse encoding backend provided by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaBackend {
    OsNative,
    FfmpegSubprocess,
    AndroidMediaCodec,
    None,
}

/// Concrete capabilities reported by the host platform so core workflows can adapt without
/// assuming desktop-only services (subprocess FFmpeg, desktop clipboard, mouse hover, etc.).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub kind: PlatformKind,
    pub storage: StorageMode,
    pub media: MediaBackend,
    pub supports_stylus_pressure: bool,
    pub supports_stylus_tilt: bool,
    pub supports_stylus_hover: bool,
    pub supports_touch_multigesture: bool,
    pub supports_system_clipboard: bool,
    pub supports_gles_fallback: bool,
}

impl PlatformCapabilities {
    pub fn desktop_default() -> Self {
        Self {
            kind: PlatformKind::Desktop,
            storage: StorageMode::DirectFilesystem,
            media: if cfg!(any(windows, target_os = "macos")) {
                MediaBackend::OsNative
            } else {
                MediaBackend::FfmpegSubprocess
            },
            supports_stylus_pressure: true,
            supports_stylus_tilt: true,
            supports_stylus_hover: true,
            supports_touch_multigesture: true,
            supports_system_clipboard: true,
            supports_gles_fallback: cfg!(any(windows, target_os = "linux")),
        }
    }

    pub fn android_default() -> Self {
        Self {
            kind: PlatformKind::Android,
            storage: StorageMode::ScopedAndSaf,
            media: MediaBackend::AndroidMediaCodec,
            supports_stylus_pressure: true,
            supports_stylus_tilt: true,
            supports_stylus_hover: true,
            supports_touch_multigesture: true,
            supports_system_clipboard: true,
            supports_gles_fallback: true,
        }
    }
}

/// System memory pressure level (maps directly to Android `ComponentCallbacks2::TRIM_MEMORY_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemoryPressure {
    #[default]
    Normal,
    Moderate,
    Critical,
}

/// Device thermal throttling state (maps directly to Android `PowerManager::THERMAL_STATUS_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThermalState {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// Adaptive memory and rendering policy for mobile/constrained devices (shared CPU/GPU RAM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobileMemoryPolicy {
    /// Total physical device RAM in MiB (e.g. 4096, 6144, 8192, 12288).
    pub device_ram_mib: u32,
    pub pressure: MemoryPressure,
    pub thermal: ThermalState,
}

impl MobileMemoryPolicy {
    pub const fn new(device_ram_mib: u32) -> Self {
        Self { device_ram_mib, pressure: MemoryPressure::Normal, thermal: ThermalState::Nominal }
    }

    /// Safe resident layer GPU texture budget in bytes. Never exceeds 1/6 of device RAM in normal
    /// conditions and scales down aggressively under memory pressure to avoid Android LMK kills.
    pub fn resident_vram_budget_bytes(&self) -> u64 {
        let base_mib: u64 = match self.device_ram_mib {
            0..=4096 => 192,
            4097..=6144 => 288,
            6145..=8192 => 384,
            _ => 512,
        };
        let scaled = match self.pressure {
            MemoryPressure::Normal => base_mib,
            MemoryPressure::Moderate => base_mib / 2,
            MemoryPressure::Critical => (base_mib / 4).max(48),
        };
        scaled * 1024 * 1024
    }

    /// Recommended thumbnail longer-side pixel limit for the Layers panel on mobile.
    pub fn thumbnail_max_side(&self) -> u32 {
        match self.pressure {
            MemoryPressure::Normal if self.device_ram_mib >= 6144 => 160,
            MemoryPressure::Normal => 128,
            MemoryPressure::Moderate => 96,
            MemoryPressure::Critical => 64,
        }
    }

    /// Target frame interval (ms) respecting thermal throttling (60 Hz nominal -> 30 Hz serious/critical).
    pub fn target_frame_interval_ms(&self) -> u32 {
        match self.thermal {
            ThermalState::Nominal | ThermalState::Fair => 16,
            ThermalState::Serious => 25,
            ThermalState::Critical => 33,
        }
    }
}

/// Lifecycle notifications delivered by the host Activity / Window to `CanvasSession`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LifecycleEvent {
    Resumed,
    Paused,
    SurfaceLost,
    SurfaceRecreated { width: u32, height: u32 },
    MemoryTrim(MemoryPressure),
    ThermalChanged(ThermalState),
    OrientationChanged { width: u32, height: u32, display_scale: f32 },
}

/// Actions the host should take immediately after forwarding a [`LifecycleEvent`] to
/// [`CanvasSession::on_lifecycle_event`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifecycleAction {
    /// Host should flush an atomic recovery snapshot to internal storage because the OS may
    /// terminate the backgrounded process without invoking a clean shutdown path.
    pub needs_recovery_snapshot: bool,
    /// Host should tear down its `wgpu::Surface` and wait for a new `ANativeWindow` / surface.
    pub surface_detached: bool,
    /// Spare GPU buffers/textures were released to honor memory pressure or pause.
    pub trimmed_memory: bool,
}

/// Read-only snapshot of the active canvas viewport transform (zoom, rotation in radians, pan).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewSnapshot {
    pub zoom: f32,
    pub rotation: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl CanvasSession {
    /// Attaches a headless GPU device and initializes the canvas at `(width, height)` with
    /// `display_scale` (for experimental mobile bring-up and automated runtime tests).
    pub fn attach_headless_for_surface(&self, gpu: sumi_gpu::Gpu, width: u32, height: u32, display_scale: f32) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        st.window_size = (width.max(1), height.max(1));
        if display_scale.is_finite() && display_scale > 0.0 {
            st.display_scale = display_scale.clamp(0.5, 8.0);
        }
        st.gpu.get_or_insert(gpu);
        st.ensure_canvas();
        if st.view.is_none() {
            st.view = Some(sumi_engine::view::View::fit((st.doc.width(), st.doc.height()), st.window_size));
        }
        st.flush();
    }

    /// Document pixel dimensions `(width, height)`.
    pub fn canvas_dimensions(&self) -> (u32, u32) {
        let st = self.shared.lock();
        (st.doc.width(), st.doc.height())
    }

    /// Snapshot of the current canvas viewport zoom, rotation, and pan.
    pub fn view_transform_snapshot(&self) -> ViewSnapshot {
        let st = self.shared.lock();
        st.view.map_or_else(
            || ViewSnapshot { zoom: 1.0, rotation: 0.0, pan_x: 0.0, pan_y: 0.0 },
            |v| {
                let origin = v.to_screen().apply(sumi_engine::geom::Vec2::ZERO);
                ViewSnapshot { zoom: v.zoom(), rotation: v.rotation(), pan_x: origin.x, pan_y: origin.y }
            },
        )
    }

    /// `(can_undo, can_redo)` availability for the active canvas history.
    pub fn history_availability(&self) -> (bool, bool) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        st.flush();
        st.canvas.as_ref().map_or((false, false), |c| (c.can_undo(), c.can_redo()))
    }

    /// Applies a [`MobileMemoryPolicy`] resident-layer texture budget to the active canvas (if any)
    /// and updates the global resident-budget hint for subsequently opened canvases.
    pub fn apply_mobile_memory_policy(&self, policy: MobileMemoryPolicy) {
        let budget = policy.resident_vram_budget_bytes();
        crate::layers::set_resident_budget(budget);
        let mut guard = self.shared.lock();
        if let Some(canvas) = guard.canvas.as_mut() {
            canvas.set_resident_budget(budget);
            if policy.pressure >= MemoryPressure::Moderate {
                canvas.let_go_of_spares();
            }
        }
        if policy.pressure >= MemoryPressure::Moderate
            && let Some(gpu) = guard.gpu.as_ref()
        {
            gpu.let_go_of_kept_buffers();
        }
    }

    /// Handles an OS lifecycle transition (Android Activity pause/resume, surface loss/recreation,
    /// orientation change, or memory trim) safely without corrupting strokes or history.
    pub fn on_lifecycle_event(&self, event: LifecycleEvent, policy: &mut MobileMemoryPolicy) -> LifecycleAction {
        match event {
            LifecycleEvent::Resumed => {
                policy.pressure = MemoryPressure::Normal;
                let mut guard = self.shared.lock();
                let st = &mut *guard;
                if let Some(canvas) = st.canvas.as_mut() {
                    canvas.set_resident_budget(policy.resident_vram_budget_bytes());
                }
                self.shared.frame(st);
                LifecycleAction::default()
            }
            LifecycleEvent::Paused => {
                {
                    let mut guard = self.shared.lock();
                    let st = &mut *guard;
                    st.finish_stroke();
                    st.settle();
                    st.flush();
                }
                self.trim_memory();
                LifecycleAction { needs_recovery_snapshot: true, surface_detached: false, trimmed_memory: true }
            }
            LifecycleEvent::SurfaceLost => {
                {
                    let mut guard = self.shared.lock();
                    let st = &mut *guard;
                    st.finish_stroke();
                    st.settle();
                    st.backdrops.clear();
                }
                self.trim_memory();
                LifecycleAction { needs_recovery_snapshot: true, surface_detached: true, trimmed_memory: true }
            }
            LifecycleEvent::SurfaceRecreated { width, height } => {
                let mut guard = self.shared.lock();
                let st = &mut *guard;
                st.window_size = (width.max(1), height.max(1));
                if let Some(canvas) = st.canvas.as_mut() {
                    canvas.invalidate();
                }
                self.shared.frame(st);
                LifecycleAction::default()
            }
            LifecycleEvent::MemoryTrim(pressure) => {
                policy.pressure = pressure;
                self.apply_mobile_memory_policy(*policy);
                self.trim_memory();
                LifecycleAction {
                    needs_recovery_snapshot: pressure == MemoryPressure::Critical,
                    surface_detached: false,
                    trimmed_memory: true,
                }
            }
            LifecycleEvent::ThermalChanged(thermal) => {
                policy.thermal = thermal;
                LifecycleAction::default()
            }
            LifecycleEvent::OrientationChanged { width, height, display_scale } => {
                let mut guard = self.shared.lock();
                let st = &mut *guard;
                st.window_size = (width.max(1), height.max(1));
                if display_scale.is_finite() && display_scale > 0.0 {
                    st.display_scale = display_scale.clamp(0.5, 8.0);
                }
                self.shared.frame(st);
                LifecycleAction::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_memory_policy_scales_with_ram_and_pressure() {
        let mut low = MobileMemoryPolicy::new(4096);
        let high = MobileMemoryPolicy::new(12288);
        assert!(high.resident_vram_budget_bytes() > low.resident_vram_budget_bytes());
        let normal = low.resident_vram_budget_bytes();
        low.pressure = MemoryPressure::Moderate;
        assert_eq!(low.resident_vram_budget_bytes(), normal / 2);
        low.pressure = MemoryPressure::Critical;
        assert!(low.resident_vram_budget_bytes() <= normal / 4);
        assert!(low.resident_vram_budget_bytes() >= 48 * 1024 * 1024);
        assert_eq!(low.thumbnail_max_side(), 64);

        low.thermal = ThermalState::Serious;
        assert_eq!(low.target_frame_interval_ms(), 25);
        low.thermal = ThermalState::Critical;
        assert_eq!(low.target_frame_interval_ms(), 33);
    }

    #[test]
    fn lifecycle_events_update_session_safely() {
        let session = CanvasSession::new(256, 256);
        let mut policy = MobileMemoryPolicy::new(6144);

        let paused = session.on_lifecycle_event(LifecycleEvent::Paused, &mut policy);
        assert!(paused.needs_recovery_snapshot);
        assert!(paused.trimmed_memory);
        assert!(!paused.surface_detached);

        let lost = session.on_lifecycle_event(LifecycleEvent::SurfaceLost, &mut policy);
        assert!(lost.surface_detached);
        assert!(lost.needs_recovery_snapshot);

        let recreated =
            session.on_lifecycle_event(LifecycleEvent::SurfaceRecreated { width: 1080, height: 2400 }, &mut policy);
        assert!(!recreated.surface_detached);
        assert_eq!(session.shared.lock().window_size, (1080, 2400));

        let rotated = session.on_lifecycle_event(
            LifecycleEvent::OrientationChanged { width: 2400, height: 1080, display_scale: 3.0 },
            &mut policy,
        );
        assert!(!rotated.needs_recovery_snapshot);
        assert_eq!(session.shared.lock().window_size, (2400, 1080));
        assert!((session.shared.lock().display_scale - 3.0).abs() < 1e-6);

        let trim = session.on_lifecycle_event(LifecycleEvent::MemoryTrim(MemoryPressure::Critical), &mut policy);
        assert!(trim.trimmed_memory);
        assert!(trim.needs_recovery_snapshot);
        assert_eq!(policy.pressure, MemoryPressure::Critical);

        let resumed = session.on_lifecycle_event(LifecycleEvent::Resumed, &mut policy);
        assert!(!resumed.needs_recovery_snapshot);
        assert_eq!(policy.pressure, MemoryPressure::Normal);
    }
}
