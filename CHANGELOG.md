# Changelog

## [0.1.7] - 2026-12-02

This development cycle combines the internal 0.1.4–0.1.6 milestones with the 0.1.7 desktop workspace and the experimental Android foundation.

### Added

- Advanced drawing rulers, a dedicated geometric shape tool, Surrounding Fill and Erase, global colour selection and a Blur Brush.
- Editable adjustment layers in `.sumi` documents, with masks, clipping and group scope. New filters include Levels, Brightness/Contrast, Grayscale, Mosaic, Drop Shadow with Outer Glow, and manga focus/speed lines.
- An experimental Android ARM64 Rust runtime for the shared canvas, gestures, stylus input, memory policy and recovery. Device and native surface validation are still pending.

### Changed

- When the vertical Tool Rail is shown, Paint, Smudge and Erase live exclusively in the rail alongside Geometric Shapes (`SHAPE_SQUARE` icon), fills, and canvas utilities — removing duplicate top-bar buttons, redundant `Magic Wand`, and redundant `Comic` slots (on narrow windows without the rail, Paint, Smudge, and Erase remain in the top bar while extra tools move to the compact More tools menu). Bucket Fill controls sit below document tabs, with brush controls out of the way while filling.
- The Studio Dock remembers its tab, size and collapse state, and activating Brushes while docked switches to the dock's Brushes tab instead of opening a duplicate Brush Library popover. The compact colour picker shows recent colours; brush size and opacity can be entered numerically with clear track spacing.

### Fixed

- Hardened artwork and recovery saves against interruption, and prevented saving an inactive tab to another document's path.
- Improved cancellation and cleanup for time-lapse export and added coverage for Linux PDF import.
- Fixed compositor caching, clipping merges, and GPU surface recovery. Hardened document parsing, import and codec limits.
- Bounded Adjustment, Layer Opacity, Selection threshold, and Geometric Shape context bars strictly inside `canvas_rect` so they never overlap the Tool Rail or Studio Dock, and cleared the floating `SideBar` below active adjustment bars in compact windows.

## [0.1.3] - 2026-11-29

### Added

- Added native `ColorDodgeGlow` and `AddGlow` blend modes across the engine and GPU shaders.
- Added Inkstone / Washi mineral theme palette, docked HSV colour triangle, multi-document tabs, automatic crash-recovery snapshots with Gallery banner, and Comic & Manga tools (speech balloons, divided panel frames, screentones).
- Added desktop Tool Rail, stacked Studio Dock (`Colour`, `Brushes`, `Navigator`, `Comic`), ibisPaint-style Lasso Fill, and configurable MP4 time-lapse export speeds.
- Added ibisPaint-style Brush Creator with procedural tips and portable `sumi-brush:v1:` / `.sumibrush` community recipes.
- Added desktop Gallery right-click context menus, instant header search (`Ctrl+F`), sort modes (`Recent`, `A–Z`, `Size`), and Start Deck Studio templates (`Manga B4`, `Webtoon`, `Sticker α`).
- Added CSP/ibisPaint-style Bucket Fill controls (`Thresh`, `Expand`/`Shrink`, `Close Gap`, and `Src`: Reference / All Layers / Active Layer) plus docked Brushes tab and mineral-themed Settings.
- Added CLIP STUDIO PAINT palette import (`.cls` / `.pcs`).

### Changed

- Made `.clip` and `.kra` import-only (saving/exporting uses native `.sumi` and standard interchange formats) with improved migration diagnostics.

### Fixed

- Fixed Wayland UI freezes and crashes (`SIGABRT`) when exporting PNG/JPEG/PSD/PDF/TIFF or saving `.sumi` packages by moving time-lapse packaging off the main thread, gating it to `.sumi` packages, and draining `ffmpeg` stderr concurrently to avoid pipe deadlocks.
- Fixed multi-tab `Save As` attribution across tab switches and Gallery views, reconciled open tabs when artworks are deleted/stacked/renamed in the Gallery, and restored `autosave`/`tracking` on partial `close_all_tabs` failures.
- Fixed Brush Creator `Copy Recipe` clipboard persistence on Linux Wayland/X11, Gallery `LayersPdf` multi-page export, Crash Recovery snapshot cleanup after reopening, live `Pour` source/threshold re-measurement, `Ctrl+S` sync to external `.sumi` paths after `Save As`, and collision-free atomic `write_whole` staging.

### Platforms

- Linux x86_64: AppImage, Debian package, portable tarball, and AUR (`sumi-bin`).
- Windows x64 and ARM64: MSI installer and portable ZIP (availability depends on CI results).
- Nix: `github:mafuzyk/sumi/v0.1.3`.
- No macOS package in this release.

## [0.1.2] - 2026-11-21

### Fixed

- Restored real-time time-lapse replay: 1× now advances at the recorded 30 frames per second of wall-clock time, and faster speeds account for delayed redraws without drifting.
- Replaced blocking Linux portal/Zenity-dependent file and folder dialogs with in-window choosers throughout the desktop application, including brush sources, fonts, profiles, materials, plugins, Save As, exports, and gallery sharing.
- Prevented accidental overwrites by confirming the final destination filename and its extension before replacing an existing file. Save dialogs now keep the filename while browsing folders and never mistake a folder for a file destination.
- Kept file dialogs above editor overlays, prevented exporting into a different artwork after switching canvases, and kept temporary videos safe when saving to their own generated path.
- Moved Linux error notifications into the application instead of blocking on external dialogs; video copies remain asynchronous and clean up their temporary files after completion or cancellation.

### Platforms

- Linux x86_64: AppImage, Debian package and portable tarball.
- Windows x64 and ARM64: MSI installer and portable ZIP (availability depends on CI results).
- Nix: `github:mafuzyk/sumi/v0.1.2`.
- No macOS package in this release.

## [0.1.1] - 2026-11-20

### Changed

- Redesigned the desktop Start Deck and added functional time-lapse transport controls, including timeline seeking and playback speed.
- Removed dormant Android and iOS frontend code from the desktop release while retaining shared artwork assets and compatibility paths.
- Improved time-lapse player frame-window reuse, forward and backward seeking, and cancellation of superseded video readers.

### Fixed

- Prevented paused previews from blocking export and import: operations with `Required` decoder priority can preempt a replay, and a new replay may preempt another only after sustained backpressure. Active replays can now coexist through slow decoder startup without cancelling one another.
- Kept at most one native video decoder/FFmpeg reader active while ensuring cancelled readers are stopped and their subprocesses reaped.
- Made time-lapse export and export-card cancellation interrupt blocked readers, including when they are waiting for the decoder permit.
- Isolated decoder lifetime regressions across the video and time-lapse test modules so parallel tests do not interfere with one another.

### Platforms

- Linux x86_64: AppImage, Debian package and portable tarball.
- Windows x64 and ARM64: MSI installer and portable ZIP.
- Nix: versioned flake package and application.
- macOS builds are not included in this release.

## [0.1.0] - 2026-11-20

- Initial public desktop release for Linux and Windows, with drawing, layers, gallery, import/export, animation, time-lapse, plugins and 3D painting.

[0.1.3]: https://github.com/mafuzyk/sumi/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/mafuzyk/sumi/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/mafuzyk/sumi/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/mafuzyk/sumi/releases/tag/v0.1.0
