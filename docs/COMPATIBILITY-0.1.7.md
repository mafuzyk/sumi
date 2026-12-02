# Sumi 0.1.7 Compatibility Matrix

Release candidate scope: milestones **0.1.4** (Stability), **0.1.5** (Drawing Tools), **0.1.6** (Composition & Filters), and **0.1.7** (Track A Android Foundation + Track B Desktop UI/UX).

---

## 1. Platform Support & GPU Backends

| Target | Surface / UI | GPU Backend | Status in 0.1.7 RC |
|---|---|---|---|
| **Windows (`x86_64-pc-windows-msvc`)** | Desktop (`sumi-desktop`, `eframe`/`winit`) | Vulkan / DX12 (`wgpu`) | Verified (`cargo test --workspace --locked`, release build, headless Vulkan captures) |
| **Linux (`x86_64-unknown-linux-gnu`)** | Desktop (`sumi-desktop`, `eframe`/`winit`) | Vulkan (`wgpu`) | Verified in WSL2 Arch container (`sumi-engine`, `sumi-android`, `sumi-desktop`, `packaging/linux/test_packaging.py`) |
| **Android ARM64 (`aarch64-linux-android`)** | Experimental Track A Rust runtime (`crates/android`) | Vulkan / OpenGL ES (`wgpu`) | Cross-check (`aarch64-linux-android`) & host GPU/gesture unit tests verified; native host/APK & physical ARM64 device runtime remain open gates |
| **macOS (`aarch64` / `x86_64`)** | Desktop (`sumi-desktop`) | Metal (`wgpu`) | Source support via `wgpu`; unverified in this CI environment |

---

## 2. Document, Brush, and Asset Compatibility

| Format | Direction | Scope / Guarantee | Crate / Module |
|---|---|---|---|
| **`.sumi` / `.artwork`** | Read & Write | Backward compatible with `0.1.3`–`0.1.6` fixtures (`sumi-0.1.3.sumi`); forward-safe preservation of `AdjustmentSpec::Unknown` without silent rasterization; multi-tab recovery & autosave | `crates/engine`, `crates/core` |
| **`.psd` / `.psb`** | Import & Export | Layers, blend modes, opacity, masks, color modes | `crates/engine/src/psd.rs` |
| **`.clip` (Clip Studio Paint)** | Import | Raster layers, hierarchy, masks, compression | `crates/sumi-clip`, `crates/clip-core` |
| **`.kra` (Krita)** | Import | Layered archive and blending semantics | `crates/engine/src/krita.rs` |
| **`.procreate` / `.brush` / `.brushset`** | Import | Canvas layers and Procreate brush recipes | `crates/engine/src/plist.rs`, `brushlibrary.rs` |
| **`.abr` / `.gbr` / `.sut`** | Import | Photoshop/GIMP brush tips & CSP subtool recipes | `crates/engine/src/abr.rs`, `gbr.rs`, `csp.rs` |
| **PNG / JPEG / WebP / TIFF / PDF** | Import & Export | Color-managed raster & layered PDF I/O (ICC profiles via `crates/engine/src/icc.rs`, CMYK preview) | `crates/engine/src/formats.rs` |
| **GIF / APNG / MP4 / HEVC (FFmpeg)** | Export | Animated timeline & time-lapse export with timeout, cancellation, and subprocess cleanup | `crates/core` |
| **OBJ / USD / USDZ / glTF** | Import | 3D model painting texture sets & lighting preview (`OBJ` / `USDZ` export) | `crates/engine/src/mesh.rs`, `gltf.rs`, `desktop/src/lighting.rs` |
| **Plugins (`plugins/*`)** | Runtime | Non-destructive GPU filter shaders & vector layers (`outline`, `posterise`, `vector-layers`) | `plugins/` |

---

## 3. UI Themes, Input, and Ergonomics (`0.1.7` Track B)

- **Mineral Themes**: Dark (`Slate`) default and Light (`Washi`), plus Mineral Accents persisted in `interface` preferences (`desktop/src/prefs.rs`).
- **Workspace Layouts**: Adaptive `Layers` dock + `Studio Dock` (`Colour`, `Brushes`, `Nav`, `Comic`), persistent `side_bar_shown` and `layers_dock` toggles, right-handed and left-handed mirror layouts.
- **Tool Controls**: Non-overlapping context bars (`Bucket`, `QuickShape`, `Transform`, `Selection`), `SideBar` numeric `DragValue` percentage readouts separated cleanly from slider tracks, unified `7.0` corner radii across dock chips and controls, explicit disabled states for invalid layer actions (`+ Mask`, `Alpha`, `Clip`, mask blend mode).
- **Input Hardware**: Mouse, stylus pressure/tilt/roll (`PenSample`), palm rejection & gesture FSM (`crates/android`), left/right hand ergonomics.

---

## 4. Open Pre-Public-Release Gates

1. **Physical Android ARM64 hardware run**: Execute APK build with Android NDK/SDK and validate surface recreation, multi-touch pan/zoom/rotate, two/three-finger undo/redo, stylus pressure, and palm rejection on physical ARM64 hardware (`adb`/NDK absent in current workstation).
2. **Windows `.msi` / Linux `.deb` & `.AppImage` packaging**: `wix` (WiX Toolset v5), `nfpm`, and `appimagetool` are not installed locally; reproducible portable archives (`sumi-0.1.7-windows-x64-portable.zip` and `sumi-0.1.7-linux-x86_64.tar.gz`) are built in `dist/` instead.
3. **AUR metadata update (`packaging/aur/`)**: `PKGBUILD` and `.SRCINFO` remain at `0.1.3` intentionally until the tagged public `0.1.7` release tarball SHA-256 is finalized and user authorization to publish is given.
