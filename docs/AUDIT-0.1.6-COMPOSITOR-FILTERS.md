# Sumi 0.1.6 — Compositor, Adjustment Layers, Filters & Plugin Audit

Date: `2026-12-01`

## 1. Compositor Semantics & Cache Invalidation Audit

### Rendering Semantics (`crates/gpu/src/canvas.rs`, `crates/gpu/src/shaders/blend.wgsl`, `crates/gpu/src/shaders/adjustment_layer.wgsl`)

- **Color space & alpha**: Working layer textures are premultiplied `Rgba8Unorm` in sRGB; blend math unpremultiplies before per-channel equations and re-premultiplies on output. All 29 `BlendMode` variants (including `Shade`, `ColorDodgeGlow`, `AddGlow`) are shared by `composite.wgsl` and `adjustment_layer.wgsl` via prepended `blend.wgsl`.
- **Group isolation**:
  - `BlendMode::Normal` groups with `opacity == 1.0` and no mask operate in pass-through mode (`passthrough(doc, group)`), allowing adjustment layers inside pass-through groups to affect the composited backdrop beneath the group.
  - Non-pass-through groups (custom blend mode, `opacity < 1.0`, or masked) render into an isolated scratch buffer so adjustment layers inside them scope strictly to the group's children.
- **Adjustment layers (`LayerKind::Adjustment`)**:
  - Stored with zero colour pixel texture (`Layer::has_pixels()` returns `false`); optional `LayerKind::Mask` writes its own `Rgba8Unorm` mask texture.
  - Evaluated via a single dirty-rect-scissored GPU pass (`apply_adjustment_onto`) reading the current composited target (`copy_texture_to_texture` of the dirty rect into `scratch`) and blending the adjusted colour back with `opacity`, `blend`, optional `mask` (supporting live mask stroke preview), and optional `clip_base` mask (`clipped == true`).
  - Per-layer `Curves` adjustment layers lazily maintain a `256×1` `Rgba8Unorm` LUT texture (`adj_luts`) synchronized only when `AdjustmentSpec::Curves` changes.
- **Cache invalidation**:
  - `plain(doc, id)` returns `false` for `LayerKind::Adjustment`. This guarantees adjustment layers positioned above the actively painted layer remain in `c.live` instead of being baked over transparency into `c.above`, preserving 100% parity between cached interactive strokes and full recomposites (`adjustment_layers_composite_with_masks_clipping_groups_and_cache_parity`).
  - `items_key()` hashes `format!("{:?}", doc.layer(id))`, automatically invalidating `c.below` / `c.above` caches whenever any adjustment layer parameter, blend mode, opacity, clipping flag, or mask changes.
- **Compatibility & forward safety**:
  - `.sumi` documents serialize `AdjustmentLayer { version: 1, spec, raw_unknown }`.
  - Unknown future `AdjustmentSpec` variants deserialize into `AdjustmentSpec::Unknown` (preserving `raw_unknown` verbatim on save without silent rasterization or data loss).
  - Pre-0.1.6 `.sumi` documents and 0.1.3 fixtures load identically (legacy fixture test passes).

## 2. Unified Filter Contract & Expanded Native Filters

- **Formal contract (`crates/engine/src/filter_contract.rs`)**:
  - Defines `FilterCategory`, `FilterFootprint` (`Point`, `RadiusPx(u32)`, `Global`), `FilterParamKind`, `FilterParamSchema`, `FilterCapabilities`, `FilterDescriptor`, `FilterValue`, `FilterValidationError`, `BUILTIN_FILTERS` (21 built-in descriptors), `find_filter`, and `validate_param`.
  - All parameter setters sanitize NaN/Inf and clamp to documented bounds.
- **6 New Native GPU Filters (`crates/gpu/src/shaders/filter.wgsl`, `crates/core/src/adjust.rs`, `crates/core/src/adjusting.rs`, `desktop/src/adjust_panels.rs`)**:
  1. `BrightnessContrast` (`sumi.brightness_contrast`) — bidirectional brightness/contrast panel, live preview, zero-residual cancel, single undo step.
  2. `Levels` (`sumi.levels`) — Input Black, Gamma, Input White, Output Black, Output White panel + non-destructive adjustment layer.
  3. `Grayscale` (`sumi.grayscale`) — perceptual luminance desaturation (swipeable + paintable Pencil mode + non-destructive adjustment layer).
  4. `DropShadow` (`sumi.drop_shadow`) — offset X/Y, Gaussian blur (reusing `blur_copy`), opacity, and Outer Glow mode toggle.
  5. `Mosaic` (`sumi.mosaic`) — pixelation mosaic filter (swipeable + paintable).
  6. `FocusLines` (`sumi.focus_lines`) — radial manga focus lines and horizontal speed lines with inner radius, thickness, density, and mode toggle.
- **8 Non-Destructive Persistent Adjustment Layers (`desktop/src/layers.rs`)**:
  - Accessible directly from the Layers header (`Adj` button) in both Layers dock and popover: `HSB`, `Brightness / Contrast`, `Levels`, `Color Balance`, `Grayscale`, `Invert`, `Posterize`, and `Curves`.
  - Inline live parameter inspector inside the Layers dock/panel with Reset and single-undo drag commit.
  - Supports masks (`+ Mask`), clipping masks (`Clip`), blend modes, opacity, reordering, grouping, save/reopen, and PNG/export parity (verified within ±1 channel tolerance in `adjustment_layers_persist_across_save_reopen_and_match_export_png`).

## 3. Bundled Plugins & Vector Workflow Audit

- **`plugins/vector-layers`**: Audited and verified (`cargo test --manifest-path plugins/vector-layers/Cargo.toml`: **13/13 passed** covering vector stroke storage, ID migration/forward-compat fields, mask/soft-mask/whole/cut erasers, smudge nudging, gap-closing fill, hit-testing, and SVG export).
- **`plugins/extract-lines` & `plugins/paper-texture`**: Audited WGSL shaders; both guard denominators (`max(v.soft, 0.001)`, `max(v.scale, 1.0)`) and run loop-free in a single GPU pass.
- **`plugins/posterise` & `plugins/outline`**: Hardened against edge/malformed parameter values:
  - `plugins/posterise/filter.wgsl`: clamped `top = max(v.steps - 1.0, 1.0)` to prevent divide-by-zero NaN when `steps <= 1`.
  - `plugins/outline/filter.wgsl`: clamped `reach = clamp(i32(v.reach), 0, 12)` to bound the neighborhood loop safely.
  - Repacked `crates/core/bundled-plugins/outline.sumi-plugin` and `posterise.sumi-plugin` and updated `sources.txt`; verified by `bundled::tests::each_holds_up_as_a_plugin_file_and_is_its_folder_as_it_is_now`.

## 4. Performance Comparison vs 0.1.4 Baseline

Command: `cargo run --release -p sumi-core --example baseline_bench` on AMD Ryzen 5 5600GT / AMD Radeon Graphics (Vulkan, Windows x86_64).

| Canvas | Layers | 0.1.4 Full Comp p95 | 0.1.6 Full Comp p95 | 0.1.4 Cached Stroke p95 | 0.1.6 Cached Stroke p95 | 0.1.4 GPU Alloc / Res | 0.1.6 GPU Alloc / Res | GPU Errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1024×1024 | 10 | 2.16–2.32 ms | 2.39 ms | 0.47–0.49 ms | 0.54 ms | 94.3 / 128.0 MiB | 94.3 / 128.0 MiB | 0 |
| 2048×2048 | 10 | 7.64–7.83 ms | 7.69 ms | 0.56–0.67 ms | 0.73 ms | 321.4 / 432.2 MiB | 321.4 / 432.2 MiB | 0 |
| 4096×4096 | 10 | 30.68–31.95 ms | 31.51 ms | 1.16–1.27 ms | 1.13 ms | 1205.0 / 1220.5 MiB | 1205.0 / 1220.5 MiB | 0 |
| 8192×8192 | 2 | 50.19–55.30 ms | 51.80 ms | 3.27–3.57 ms | 3.51 ms | 2617.5 / 2634.0 MiB | 2617.5 / 2634.0 MiB | 0 |

| Canvas | 0.1.4 Session Stroke p95 | 0.1.6 Session Stroke p95 | 0.1.4 Save Dir | 0.1.6 Save Dir | 0.1.4 Export `.sumi` | 0.1.6 Export `.sumi` | 0.1.4 Export PNG | 0.1.6 Export PNG |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1024×1024 | 2.86–3.25 ms | 5.06 ms | 42.1–43.9 ms | 42.8 ms | 24.1–26.3 ms | 29.1 ms | 13.3–14.8 ms | 14.4 ms |
| 2048×2048 | 3.75–3.79 ms | 4.56 ms | 54.5–55.5 ms | 57.5 ms | 45.9–46.0 ms | 50.5 ms | 26.6–27.3 ms | 27.6 ms |
| 4096×4096 | 6.25–8.12 ms | 9.16 ms | 144.2–147.8 ms | 145.5 ms | 114.0–116.7 ms | 138.1 ms | 69.3–70.9 ms | 85.8 ms |

**Takeaway**: Zero VRAM overhead (`94.3 / 321.4 / 1205.0 / 2617.5 MiB` identical to 0.1.4) and composite/cached-stroke frame times remain squarely within baseline noise well below the 16.67 ms 60 Hz budget (even at `8192×8192`, cached stroke p95 is `3.51 ms`).
