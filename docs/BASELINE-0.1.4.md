# Sumi 0.1.4 — Stability Audit & Performance Baseline

Generated on `2026-12-01` from commit baseline `b207f5a` + 0.1.4 stabilization fixes.

## Verification status

Sections 2.1 and 2.2 describe the incoming stabilization tree. Section 2.3 records two Windows runs after the recovery journal and time-lapse changes.

| Area | Evidence and outstanding checks |
| --- | --- |
| Windows | `cargo test --workspace --locked` passed 2,025 tests with 32 tests ignored after the recovery changes. The Windows desktop built with the FFmpeg cancellation changes. A subsequent `cargo clippy --workspace --all-targets --locked -- -D warnings` exited successfully. Its log still includes warnings from the vendored `clip-core` dependency. |
| Windows application | The development executable opened the real 0.1.3 fixture in an isolated profile. Drawing, undo, redo, and Save As to a dotted filename worked. After a second stroke, the autosave wrote a recovery snapshot while the external package kept its original hash. A forced exit and restart surfaced the draft in the gallery. Opening it restored both strokes and consumed the snapshot. Reopening the externally saved file in a clean profile showed just the first stroke. |
| Recovery snapshots | A test failed on the incoming code after the first rename hid the previous snapshot. The focused suite passed on Windows and Arch WSL2 after the repair. It checks all four interruption points, active-session exclusion, and cleanup. |
| External `.sumi` | A gallery autosave can now leave the external destination dirty, so the editor keeps its recovery until the external save catches up. A desktop regression exercises that distinction with a real `CanvasSession` save. |
| Gallery artwork folder | Replacing layers one file at a time could leave old document metadata paired with new pixels after a failure. A rollback journal now covers the document, layers, and model textures. The isolated regression passed on Windows and Arch WSL2 and exercised a failed publication, an interruption before commit, a clean retry, and recovery of a fully written first save. |
| Time-lapse | The package writer holds the artwork lock until it has read the video segments. Purge runs off the UI thread and waits for the same lock. Regression coverage includes holding the lock through the write and reopening a tab while a frame is being recorded. |
| Linux and FFmpeg | Linux validation uses Arch WSL2 and its Vulkan software driver. The focused tests ran Sumi's FFmpeg module against FFmpeg 9.1 and passed the full-pipe cancellation, partial-frame cancellation, partial-file cleanup, six-frame round trip, and fractional-frame-rate checks. The GPU encoder discovery test is opt-in. [FFmpeg Builds release](https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/tag/autobuild-2026-11-30-12-45) |
| Linux PDF | Poppler 26.11.0 was extracted from signed Arch packages. The exact `pdfinfo` and `pdftoppm` command lines used by Sumi rasterized a two-page red and blue PDF to two 600×600 PNGs with the correct center pixels. The two-page integration test now covers the Linux `draw_pages` path when Poppler is available. [Arch Poppler package](https://archlinux.org/packages/extra/x86_64/poppler/) |
| Formatting | The CI `cargo fmt --check` command passed with Rust 1.99.0. The same command reported formatting differences on a fresh archive of `b207f5a`. |
| 0.1.3 compatibility | The installed Windows Sumi 0.1.3 saved the 240×180 package in `crates/core/tests/fixtures/sumi-0.1.3.sumi`. The integration test passed against the Windows release libraries. It imports the package, saves it to the gallery, reopens it, and checks every stored layer byte. The candidate also loaded the 0.1.3 brush library in a clean profile and drew a visibly hollow stamp with the custom tip saved in the old app. The recipe codec matches `b207f5a` byte for byte after formatting both versions with Rust 1.99.0. |

The 0.1.4 gate still needs the Linux workspace run and longer-session resource checks. Record the observed results before advancing to 0.1.5.

## 1. Test Environment

- **CPU**: AMD Ryzen 5 5600GT
- **GPU**: AMD Radeon(TM) Graphics (integrated, 2 GiB dedicated VRAM + shared system RAM)
- **Graphics Backend / Driver**: Vulkan — AMD proprietary driver `22.20.27.09` (Windows driver `31.0.12027.9001`), `max_texture_dimension_2d = 16384`, `max_buffer_size = 2048 MiB`
- **OS**: Windows x86_64 + WSL2 Arch Linux (`Sharky-Linux-CI`, kernel `6.18.58.1-microsoft-standard-WSL2`)
- **Toolchain**: `rustc 1.100.1` / `cargo 1.100.1`, Rust edition 2024, MSRV `1.95`
- **Command**: `cargo run --release -p sumi-core --example baseline_bench`

## 2. Reproducible Performance Measurements

### 2.1 GPU Canvas (Strokes, Composition, VRAM)

10 layers with mixed blend modes (`Normal`, `Multiply`, `Screen`, `Overlay` at 85% opacity), except `8192×8192` tested with 2 layers. Every measurement includes `gpu.flush()` synchronization.

| Canvas | Layers | Create + 1st Render | Uncached Stroke (64 stamps) med / p95 | Full Composite (uncached) med / p95 / max | Cached Stroke (16 stamps) med / p95 | Counted Textures | GPU Alloc / Reserved | GPU Errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1024×1024 | 10 | 33.82 ms | 1.34 / 17.78 ms | 4.94 / 11.34 / 11.48 ms | 0.70 / 5.67 ms | 85.9 MiB | 94.3 / 128.0 MiB | 0 |
| 2048×2048 | 10 | 40.74 ms | 1.89 / 74.38 ms | 21.90 / 28.19 / 28.44 ms | 0.97 / 6.65 ms | 308.5 MiB | 321.4 / 432.2 MiB | 0 |
| 4096×4096 | 10 | 102.09 ms | 11.67 / 593.59 ms | 64.40 / 69.20 / 71.19 ms | 1.91 / 9.46 ms | 1190.2 MiB | 1205.0 / 1220.5 MiB | 0 |
| 8192×8192 | 2 | 216.36 ms | 318.89 / 318.89 ms | 75.35 / 77.25 / 77.25 ms | 8.48 / 9.85 ms | 2593.6 MiB | 2617.5 / 2634.0 MiB | 0 |

*Notes*:
- Uncached stroke p95 on `2048`/`4096` includes first-time lazy allocation of `composite_second` and per-layer textures during initial painting across 10 layers; steady-state interactive drawing with composite caching (`cached_stroke16`) remains well under the 16.67 ms (60 Hz) frame budget even at `8192×8192` (`8.48 ms` median, `9.85 ms` p95).
- On AMD Radeon Vulkan, mipmapped 2D brush texture arrays (`shapes` 66 slices + `grains` 54 slices, 256×256 `R8Unorm`) align to 128 KiB per slice (+5.0 MiB over raw texel count), plus ~3% DCC metadata on render targets.

### 2.2 End-to-End Session Input & File I/O

30 stylus strokes (32 samples each, varying pressure) via `CanvasSession`, followed by directory save, directory open, `.sumi` package export, and PNG export on a temporary directory.

| Canvas | Session 32-Sample Stroke med / p95 | Save Dir | Open Dir | Export `.sumi` | Export PNG |
|---|---:|---:|---:|---:|---:|
| 1024×1024 | 1.67 / 7.66 ms | 76.8 ms | 3.5 ms | 61.5 ms (46.3 KiB) | 26.9 ms (35.2 KiB) |
| 2048×2048 | 4.69 / 7.25 ms | 122.8 ms | 3.4 ms | 76.0 ms (92.5 KiB) | 40.9 ms (107.0 KiB) |
| 4096×4096 | 9.17 / 13.42 ms | 376.4 ms | 3.2 ms | 199.0 ms (193.1 KiB) | 116.7 ms (369.7 KiB) |

### 2.3 Windows follow-up after the recovery changes

Both runs used the AMD Vulkan adapter in section 1 and the release build of `baseline_bench`. Each row gives the range across two successful runs. Other builds were active during the measurements, so these comparisons establish the observed range without attributing changes in timing to a specific patch.

| Canvas | Uncached stroke p95 | Full composite p95 | Cached stroke p95 | GPU allocated / reserved | Reported GPU errors |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1024×1024, 10 layers | 9.10–9.49 ms | 2.16–2.32 ms | 0.47–0.49 ms | 94.3 / 128.0 MiB | 0 |
| 2048×2048, 10 layers | 27.77–29.25 ms | 7.64–7.83 ms | 0.56–0.67 ms | 321.4 / 432.2 MiB | 0 |
| 4096×4096, 10 layers | 87.23–96.50 ms | 30.68–31.95 ms | 1.16–1.27 ms | 1205.0 / 1220.5 MiB | 0 |
| 8192×8192, 2 layers | 122.12–282.95 ms | 50.19–55.30 ms | 3.27–3.57 ms | 2617.5 / 2634.0 MiB | 0 |

| Canvas | Session stroke p95 | Save directory | Open directory | Export `.sumi` | Export PNG |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1024×1024 | 2.86–3.25 ms | 42.1–43.9 ms | 1.4–1.5 ms | 24.1–26.3 ms | 13.3–14.8 ms |
| 2048×2048 | 3.75–3.79 ms | 54.5–55.5 ms | 1.4–1.6 ms | 45.9–46.0 ms | 26.6–27.3 ms |
| 4096×4096 | 6.25–8.12 ms | 144.2–147.8 ms | 1.7 ms | 114.0–116.7 ms | 69.3–70.9 ms |

The first run's process peak working set reached 2,168 MiB. GPU allocation counts and exported file sizes matched the incoming measurements across every reported size. At 8192×8192 the uncached stroke estimate uses two layer samples per run. The input measurements time the software stroke path. Physical pointer-to-photon timing and long-session memory reclamation remain separate checks.

## 3. 0.1.4 Hardening Summary (Resolved P0/P1 Defects)

- **Windows crash & teardown**: Fixed `0xc0000005` (`atidxx64.dll`) process-exit crash after WinRT PDF rendering by adding `WinRtGuard` (`RoInitialize` + `CoFreeUnusedLibrariesEx(0, Some(0))` + `RoUninitialize`); balanced `CoUninitialize()` on Windows Media Foundation teardown (`desktop/src/video.rs`); fixed Windows `ERROR_ACCESS_DENIED (5)` during atomic `.clip` writes (`crates/clip-core/src/write.rs`).
- **Compositor, GPU & history**: Fixed `remake_cache` pass-through group corruption (`plain(doc, item)`), `merge_down`/`merge_many` missing clip-base mask & opacity, `draw_group_onto` pass-through child blending, `composite.wgsl` sharp grain mip-level clamp, `collect_layers` pruning `Op::Flip` undo snapshots & stale `versions`/`changed`, `start_reading_part` `max_buffer_size` & `OutOfMemory` error scope, `Screen` resize/lost/suboptimal/minimized (`0×0`) recovery, `release_canvas()` & `trim_memory()` GPU cleanup across tabs, `add_mask` before GPU init white-pixel queuing, and single-step undo collapse for transform + selection movement.
- **Persistence, autosave & tabs**: Fixed `next_session_id()` cross-launch uniqueness (SplitMix64), `commit_pair` rename ordering & `.bak` orphan recovery, `read_stack` preserving mendable artworks until `recover_lost_artworks()`, `write_order_with` serialization, `write_artwork` atomic `Saved` commit on failure, `keep_saved` baseline preservation on tab switches, `close_tab` inactive tab isolation, `Action::Gallery` saving active & background tabs before teardown, `Action::SaveAs` concurrency guard & external `.sumi` recovery retention, and `with_extension` preserving dotted stems (`ch1.2.sumi`).
- **Engine, parsers & codecs**: Fixed `Flood::mask_closed` `open_seeds` scanline bug + NaN/Inf guards, `Sample::is_finite()` tilt/azimuth/roll + `walk_piece` NaN/extreme-coord guard, `Document::repaired`/`new_id` `u64::MAX` overflow, `zip::names_in_file` 1 GiB EOCD OOM bomb, `applz4`/`lzo` allocation & limit guards, `native.rs` cyclic `SilicaGroup` stack-overflow guard & synchronous tile fallback, `krita`/`abr`/`brushfile`/`psd`/`csp`/`formats`/`sumi-clip` memory & NaN/Inf bounds, `clip-core` LZF OOB panic & inverted `ColorBurn`/`ColorDodge` conditions.
- **Timelapse & export**: Added per-artwork lock across recording/packaging/purge, isolated cross-tab `"Purge Video?"` confirmation by artwork directory, guarded `TimeLapseUi` blocking & `Drop` cleanup + export worker panic `EndGuard`, fixed `ffmpeg` error/cancel subprocess termination & exit-status verification, and fixed `animated_export` cancellation and `OwnedExport` temp cleanup across OSes.
