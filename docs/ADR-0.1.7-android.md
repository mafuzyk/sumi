# ADR 0.1.7 — Sumi Android ARM64 Foundation

- **Status**: Experimental Rust runtime. The native host and the physical-device gate are still open.
- **Date**: `2026-12-01`
- **Target ABI**: `aarch64-linux-android` (`arm64-v8a`)
- **Minimum Android API**: **API 29 (Android 10)** — scoped storage + Storage Access Framework (SAF), Vulkan 1.1 baseline, `AHardwareBuffer`, modern stylus `MotionEvent` tilt/orientation/hover APIs.
- **Target SDK**: **API 35 (Android 15)**.

## 1. Platform-Service Boundary Audit

`sumi-engine`, `sumi-gpu`, and `sumi-core` were audited against Android ARM64 compatibility (`cargo check --target aarch64-linux-android`).

| Service | Desktop (`desktop/`) | Android (`crates/android/` + 0.2.0 shell) | Core Boundary |
|---|---|---|---|
| **Input** | `winit`, Win32 Pointer/Wintab, Wayland tablet-v2, XInput2, AppKit | Android `MotionEvent` (`TOOL_TYPE_FINGER`/`STYLUS`/`ERASER`/`MOUSE`), `AXIS_PRESSURE`/`TILT`/`ORIENTATION`, `FLAG_CANCELED`, `touchMajor` | `sumi-core::Touch` (`touch.rs`), `View::gesture`, `PenSample`, `PointerKind` |
| **Storage** | Direct filesystem + `rfd` native file pickers | App-private internal storage for live workspaces & crash recovery + Android SAF (`ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`) for import/export | `StorageMode::ScopedAndSaf`, `CanvasSession::save`/`open`, atomic recovery snapshots |
| **GPU** | Vulkan / DX12 / Metal / OpenGL (`wgpu`) | Vulkan 1.1 primary (with Mali AFBC uncompressed texture workaround already in `sumi-gpu`) + OpenGL ES 3.x fallback (`wgpu` `gles` feature enabled for `target_os = "android"`) | `sumi-gpu::Gpu::backends()`, `sumi_core::configure()` |
| **Media** | Media Foundation (Win), AVFoundation (macOS), FFmpeg subprocess (Linux) | Android `MediaCodec` + `MediaMuxer` (no subprocess FFmpeg) | `MediaBackend::AndroidMediaCodec` in `PlatformCapabilities` |
| **Clipboard** | `arboard` | Android `ClipboardManager` (ContentProvider URIs for images) | Host service outside `sumi-core` |
| **Lifecycle** | Desktop window close/minimize | Android `Activity` `onResume`/`onPause`, `SurfaceHolder` destroy/recreate, `ComponentCallbacks2::onTrimMemory`, `PowerManager` thermal callbacks, orientation changes | `LifecycleEvent`, `LifecycleAction`, `MobileMemoryPolicy`, `CanvasSession::on_lifecycle_event` |
| **CLIP/Krita Import** | Enabled by default (`clip-import` feature via `sumi-clip`) | Optional `clip-import` feature (requires Android NDK `aarch64-linux-android-clang` for bundled `libsqlite3-sys` & `lcms2-sys`); core builds cleanly with `--no-default-features` without a C compiler | Cargo feature `sumi-core/clip-import` |

### Key Audit Finding

`sumi-engine`, `sumi-gpu`, and `sumi-core` have **zero** dependencies on `egui`, `winit`, `rfd`, `arboard`, or desktop windowing APIs. The only C dependencies in the core dependency graph live inside `sumi-clip -> clip-core` (`libsqlite3-sys` and `lcms2-sys`). Gating `sumi-clip` behind the default-enabled Cargo feature `clip-import` preserves 100% desktop parity while allowing reproducible `aarch64-linux-android` compilation of the entire painting/compositing/gesture/WASM-plugin core both with and without the Android NDK C toolchain.

## 2. Frontend Architecture Evaluation (0.2.0 Direction)

Three frontend options were compared on paper against Sumi's requirements. No comparable, device-tested frontend prototypes are available yet.

| Criterion | Option 1: Pure `egui` (`winit` AndroidActivity) | Option 2: Fully Native Android (Kotlin/Compose) duplicating logic | Option 3: **Hybrid — Native Android Shell (Jetpack Compose) + Direct `wgpu` Canvas `SurfaceView` via Rust `sumi-android`** |
|---|---|---|---|
| **Canvas latency & input fidelity** | Adds egui frame/event mediation; IME, system back gesture, and multi-touch stylus coalescing (`MotionEvent.getHistorical*`) are harder to tune on Android | Requires reimplementing core state if not bridged carefully | **Best**: Native `SurfaceView` feeds raw historical `MotionEvent` batches directly to `sumi-android` -> `sumi-core::Touch` and renders directly via `wgpu` (`ANativeWindow`) |
| **Android OS integration (SAF, share sheet, IME, back, haptics, accessibility)** | Requires manual JNI glue for every OS service anyway | Native | **Native** (SAF, TalkBack, predictive back, keyboard, `MediaCodec`) |
| **Shared painting/gesture/compositor code** | 100% shared | Low if logic leaks to Kotlin | **100% shared** in `sumi-engine` / `sumi-gpu` / `sumi-core` / `sumi-android` |
| **Touch ergonomics & adaptive phone/tablet layout** | Desktop-derived widgets require substantial rework for Android touch targets & sheets | Native | **Native** Material/custom Inkstone-Washi Compose sheets & bottom drawers |
| **Bring-up effort** | Likely fastest internal debug harness | Highest | Requires Android host, JNI bindings and a lifecycle-aware surface |

### Decision

Adopt **Option 3 (Hybrid: Jetpack Compose touch-first Android shell + direct `wgpu` canvas surface driven by `crates/android`)** as the architectural direction for **0.2.0 Sumi Mobile**, keeping `sumi-android` strictly UI-framework-agnostic so `egui` or headless harnesses remain usable for automated testing and early bring-up.

## 3. Memory, Thermal, Surface & Recovery Protocol

Implemented in `crates/core/src/platform.rs` and `crates/android/src/lib.rs`:

- **Adaptive resident VRAM budget (`MobileMemoryPolicy`)**:
  - `<= 4 GiB RAM`: 192 MiB normal / 96 MiB moderate / 48 MiB critical
  - `6 GiB RAM`: 288 MiB normal / 144 MiB moderate / 72 MiB critical
  - `8 GiB RAM`: 384 MiB normal / 192 MiB moderate / 96 MiB critical
  - `>= 12 GiB RAM`: 512 MiB normal / 256 MiB moderate / 128 MiB critical
  - Excess layers are automatically compressed/parked by `sumi-gpu::Canvas::set_resident_budget`.
- **Thermal policy for the host**: `Nominal`/`Fair` -> 16 ms, `Serious` -> 25 ms, `Critical` -> 33 ms. No Android frame scheduler consumes these intervals yet.
- **Recovery**: Pause, surface loss and critical memory trim queue a background recovery write through the core's transactional artwork writer. `active-recovery.sumi` is an artwork directory within app-private storage. The host receives the lifecycle action immediately and can query the write result separately. A process killed before the write completes can still lose edits since the last successful snapshot.

## 4. Shared Gesture & Input Validation

`crates/android/src/lib.rs` maps host-supplied pointer samples to `CanvasSession::touch_*` (`crates/core/src/touch.rs` + `View::gesture`). It expects the host to extract actual `MotionEvent` coordinates, history and tool flags.

- Simultaneous 2-finger pan, zoom, and free rotation (reusing `View::gesture`, zero reimplemented math).
- 2-finger tap Undo and 3-finger tap Redo (+ rapid hold repeat).
- Active stylus pressure (`0..1`), tilt (`0..PI/2`), orientation, hover tracking, and eraser end (`TOOL_TYPE_ERASER`).
- Finger painting toggle (`set_finger_paint(bool)`), leaving fingers free for gestures when disabled.
- Two-layer palm rejection: `FLAG_CANCELED` lifts only the affected pointer; the runtime also filters finger contacts at or above 42 dp at down, move and up. The core adds its pen-hover / `PEN_GONE_S` temporal palm rejection.
- **No fabricated pressure**: Capacitive finger touches explicitly pass neutral `pressure = 1.0` without simulating fake hardware pressure.

## 5. Reproducible Build & Verification Commands

```bash
# 1. Install Android ARM64 Rust target
rustup target add aarch64-linux-android

# 2. Cross-check shared engine, GPU (Vulkan + GLES), core, and Android runtime (zero NDK required)
cargo check --target aarch64-linux-android -p sumi-engine -p sumi-gpu -p sumi-android
cargo check --target aarch64-linux-android -p sumi-core --no-default-features

# 3. Experimental Rust library link with Android NDK (API 29+). This produces a library, not an APK:
# export CC_aarch64_linux_android=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/<host>/bin/aarch64-linux-android29-clang
# export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
# cargo build --release --locked --target aarch64-linux-android -p sumi-android

# 4. Run shared Android runtime, gesture, lifecycle, and recovery tests on host GPU
cargo test -p sumi-android
cargo test -p sumi-core platform::tests
```

## 6. Verification Status & Open Hardware Gate

- **Verified**:
  - `cargo check --target aarch64-linux-android -p sumi-engine -p sumi-gpu -p sumi-android` (0 errors, 0 warnings).
  - `cargo test -p sumi-android` & `cargo test -p sumi-core platform::tests` (document creation/reopen/recovery, stylus drawing, simultaneous 2-finger pan/zoom/rotate, 2/3-finger undo/redo, palm rejection, surface loss/recreation, memory pressure trim).
  - Experimental CI job wired in `.github/workflows/ci.yml`.
- **OPEN GATE (Physical Android Hardware Validation)**:
  - **Status**: **NOT EXECUTED**. The repository does not yet contain an Activity/APK or native surface binding. The current machine has no Android SDK/NDK, `adb`, or connected ARM64 Android device.
  - Before signing off, implement a minimal host and link it with the NDK, then verify on an ARM64 device (API 29+, Vulkan 1.1): `ANativeWindow` surface rendering, stylus alongside touch, and recovery across Activity pause/resume and recreation.
