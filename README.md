<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/sumi-mark-inverse.svg" />
  <img src="assets/brand/sumi-mark.svg" width="175" alt="Sumi halftone brush enso mark" />
</picture>

<h1>Sumi</h1>

<p><strong>A digital painting studio for Linux and Windows, written in Rust.</strong></p>

<p>
  Built on <a href="https://github.com/artcraft-android/procraft">ProCraft</a> — custom Rust painting engine, GPU compositing in <code>wgpu</code>, and an <code>egui</code> desktop workspace (in alpha).
</p>

<p>
  <a href="https://github.com/mafuzyk/sumi/releases"><img src="https://img.shields.io/github/v/release/mafuzyk/sumi?style=flat-square&color=35B8C5&labelColor=09202d" alt="Release" /></a>
  <a href="https://github.com/mafuzyk/sumi/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/mafuzyk/sumi/release.yml?style=flat-square&color=8CCFA8&labelColor=09202d&label=release" alt="Release workflow" /></a>
  <a href="https://aur.archlinux.org/packages/sumi-bin"><img src="https://img.shields.io/aur/version/sumi-bin?style=flat-square&color=35B8C5&labelColor=09202d&label=AUR" alt="AUR" /></a>
  <a href="LICENSE-GPL-3.0"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-7ea4b3?style=flat-square&labelColor=09202d" alt="License" /></a>
</p>

<img src="docs/images/desktop-showcase.jpg" width="900" alt="Vent — original character sketches painted in Sumi desktop (v0.1.3) by mafuzyk" />

<p><em><em>Vent</em>, original artwork painted in Sumi desktop (v0.1.3) by <a href="https://github.com/mafuzyk">mafuzyk</a>. Artwork &copy; mafuzyk — all rights reserved; this artwork belongs exclusively to mafuzyk and is not covered by the repository's code license.</em></p>

</div>

> [!NOTE]
> **`0.1.3` is the latest published desktop alpha** for Linux and Windows. This source tree is preparing **`0.1.7`** ([changelog](CHANGELOG.md)). macOS has source support without published packages. Artwork files saved before the Sumi rename (`.procraft`) continue to open.

---

<h2 align="center">Installation</h2>

```sh
# Arch Linux (prebuilt binary on AUR)
paru -S sumi-bin

# NixOS / Nix flakes (x86_64-linux & aarch64-linux)
nix run github:mafuzyk/sumi
```

Prebuilt installers and portable archives are published on [Releases](https://github.com/mafuzyk/sumi/releases):

- **Linux (`x86_64`):** `.AppImage` (glibc >= 2.35), `.deb` (Debian/Ubuntu), and `.tar.gz`
- **Windows (`x64` & `arm64`):** `.msi` installer and portable `.zip`

<details>
<summary>Runtime dependencies, building from source and packaging scripts</summary>

### System media & audio tools

- **Video / animation / PDF import:** `ffmpeg` and Poppler `pdftoppm` (`nix run` bundles both; `.deb` recommends them; AUR lists them in `optdepends`). Sumi prompts with install instructions if one is missing.
- **Audio feedback:** `pw-play`/`pw-cat`, `paplay`/`pacat`, or `aplay` on Linux (`pipewire-audio` / `libpulse` / `alsa-utils`).
- **GPU backend:** Vulkan (or OpenGL/EGL fallback on Linux via Mesa), Direct3D 12 or Vulkan on Windows, X11 or Wayland on Linux.

### Build from source

Requires Rust >= 1.95 (`edition = 2024`). CLIP STUDIO PAINT / Krita support (`crates/clip-core`) is vendored directly in the tree, so a fresh clone builds without extra checkouts:

```sh
cargo build --release --locked -p sumi-desktop   # target/release/sumi
cargo run --release -p sumi-desktop
cargo test --workspace --locked
```

### Packaging scripts

- **Windows:** `pwsh packaging/windows/package.ps1` (MSVC + WiX v5)
- **Linux:** `packaging/linux/package.sh` (`nfpm` for `.deb`, `appimagetool` for `.AppImage`)
- **AUR:** [`packaging/aur/PKGBUILD`](packaging/aur/PKGBUILD)

### Headless verification

```sh
cargo test --locked -p sumi-desktop workspace_compact_tools
cargo test --locked -p sumi-desktop workspace_headless_capture -- --ignored
```

The capture test renders the editor and a legacy `.sumi` artwork into a wgpu texture without opening a window. It requires a headless GPU adapter; set `SUMI_WORKSPACE_CAPTURES` to an output directory to save PNGs. See the [desktop validation notes](docs/VALIDATION-0.1.7.md) and the [Android foundation ADR](docs/ADR-0.1.7-android.md).

</details>

---

<h2 align="center">Screenshots</h2>

<div align="center">

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/images/studio-creator.jpg" width="440" alt="Brush Studio Creator with base templates, procedural tip builder, and live drawing pad" />
      <br />
      <sub><b>Brush Studio Creator &amp; live Drawing Pad</b></sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/images/timelapse-replay.jpg" width="440" alt="Sumi Time-lapse Replay showing 1x to 16x speed toggles and seek scrubber over Vent" />
      <br />
      <sub><b>Time-lapse Replay (<code>1×</code>–<code>16×</code> speeds &amp; seeking)</b></sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/images/gallery.jpg" width="440" alt="Sumi desktop Gallery with Start Deck presets, Studio templates, and artwork search" />
      <br />
      <sub><b>Gallery, Search &amp; Start Deck templates</b></sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/images/new-canvas.jpg" width="440" alt="Sumi New Canvas presets showing sRGB, Display P3, and CMYK options" />
      <br />
      <sub><b>Canvas presets (<code>sRGB</code>, <code>Display P3</code>, <code>CMYK</code>)</b></sub>
    </td>
  </tr>
</table>

<sub>All <em>Vent</em> artwork shown in desktop screenshots belongs exclusively to <a href="https://github.com/mafuzyk">mafuzyk</a> (&copy; mafuzyk — all rights reserved; excluded from the repository's code license).</sub>

</div>

<details>
<summary>More workspace views: Adjustments &amp; Warp/Distort transform</summary>

<div align="center">

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/images/adjust.jpg" width="440" alt="Non-destructive Hue, Saturation, and Brightness adjustment bar over dusk landscape" />
      <br />
      <sub><b>Hue, saturation &amp; brightness adjustments</b></sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/images/transform.jpg" width="440" alt="Mesh Warp transform overlay alongside Freeform, Uniform, Distort, and mesh controls" />
      <br />
      <sub><b>Freeform, uniform, distort &amp; mesh warp transforms</b></sub>
    </td>
  </tr>
</table>

</div>

</details>

---

## Studio capabilities

- **Brushes:** pressure and stylus tilt controls, custom shape and grain textures, stabilization, taper, wet colour mixing, colour dynamics, and interactive editing in **Brush Studio**.
- **Layers & memory:** 29 blend modes, non-destructive **adjustment layers** (HSB, Brightness/Contrast, Levels, Color Balance, Curves, Grayscale, Invert, Posterize), per-layer opacity, alpha lock, clipping masks, layer masks, and nested groups — layers outside the active GPU working set stay compressed until touched.
- **Colour:** disc, classic, harmony, and value pickers, custom swatch palettes, eyedropper, and ColourDrop / **Bucket** flood fill with tolerance, expand, gap close, and reference layer support.
- **Selection, shapes & transform:** automatic, freehand, rectangle, ellipse, and polyline selection tools (add, remove, invert, feather), geometric QuickShape / shape primitives, paired with freeform, uniform, distort, and warp transforms with snapping.
- **Adjustments & effects:** hue/saturation/brightness, brightness/contrast, levels, grayscale, colour balance, curves, gradient map, drop shadow / outer glow, mosaic, focus lines, Gaussian/motion/perspective blur, noise, sharpen, bloom, glitch, halftone, chromatic aberration, liquify, and clone — applied non-destructively, per layer, or painted selectively with a brush.
- **Guides & workspace ergonomics:** 2D grid, isometric, perspective, and symmetry drawing guides, comic panels, native text tool, floating reference image window, adaptive resizable **Studio & Layers docks**, persistent left/right-handed layout and sidebar toggles, and Slate (dark) / Washi (light) mineral themes.
- **Animation & time-lapse:** Animation Assist, Page Assist, background time-lapse recording with `30 fps` wall-clock replay and timeline seeking, plus `GIF`, `APNG`, `MP4`, and `HEVC` export.
- **3D painting:** load `OBJ`, `USD`, and `USDZ` models, paint directly onto 3D meshes or project through view space with environment lighting, and export textured `OBJ` / `USDZ` / maps.
- **Files & plugins:** gallery thumbnails and artwork stacks; imports `.sumi`, `.procraft`, `PSD`, `CLIP STUDIO` (`.clip`), `Krita` (`.kra`), `PDF`, and standard rasters; exports `.sumi`, `PSD`, `PDF`, layered `PDF`, `PNG`, `JPEG`, and `TIFF` (`.clip` and `.kra` are import-only). Extensible via `.sumi-plugin` bundles containing `WGSL` shaders or sandboxed WebAssembly modules under *Prefs › Plugins*.

---

## Architecture & safety

| Crate | Responsibility |
| --- | --- |
| `crates/engine` | Document model, brush kernels, stroke geometry, compressed tile storage |
| `crates/gpu` | `wgpu` rendering pipeline, display compositing, shader filters |
| `crates/core` | Canvas session orchestration, tools, gallery management, multi-format exports |
| `crates/sumi-clip` | High-level `CLIP STUDIO` (`.clip`) and `Krita` (`.kra`) document import and palette reading |
| `crates/clip-core` | Vendored low-level `.clip` / `.kra` parser (`GPL-3.0-or-later`) |
| `crates/android` | Experimental Android ARM64 (`aarch64-linux-android`) foundation: lifecycle, touch/stylus gesture FSM, surface & memory hooks |
| `desktop` | Cross-platform `egui` desktop UI, in-window file choosers, audio/video bridges |

The workspace enforces `#![deny(unsafe_code)]` (`unsafe_code = "deny"`) alongside zero-panic clippy rules (`unwrap_used`, `expect_used`, `panic`, and `indexing_slicing = "deny"` outside tests).

---

## Documentation

- [`CHANGELOG.md`](CHANGELOG.md) — release notes and the current `0.1.7` development milestone
- [`docs/COMPATIBILITY-0.1.7.md`](docs/COMPATIBILITY-0.1.7.md) — supported targets, formats, plugins, and release gates
- [`docs/VALIDATION-0.1.7.md`](docs/VALIDATION-0.1.7.md) — desktop UI captures, GPU release benchmarks, and verification steps
- [`docs/ADR-0.1.7-android.md`](docs/ADR-0.1.7-android.md) — Android ARM64 architectural decision record and prototype contract
- [`docs/AUDIT-0.1.6-COMPOSITOR-FILTERS.md`](docs/AUDIT-0.1.6-COMPOSITOR-FILTERS.md) — compositor, adjustment layer, and WGSL filter audit
- [`docs/BASELINE-0.1.4.md`](docs/BASELINE-0.1.4.md) — 0.1.4 stability & GPU baseline
- [`docs/plugins.md`](docs/plugins.md) — `.sumi-plugin` specification, filter hooks, and examples in [`plugins/`](plugins/)
- [`docs/icons/STYLE_GUIDE.md`](docs/icons/STYLE_GUIDE.md) — icon grid and stroke rules
- [`ATTRIBUTION.md`](ATTRIBUTION.md) — asset authors, test fixtures, and upstream credits

---

## License

Sumi is released under the [GNU General Public License v3.0 or later](LICENSE-GPL-3.0) (`GPL-3.0-or-later`).

Code and assets predating the Sumi integration remain available under either the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE) at your option; see [`NOTICE`](NOTICE) and [`ATTRIBUTION.md`](ATTRIBUTION.md). Bundled components include the Inter typeface (`OFL-1.1`), Lucide icons (`ISC` / `MIT`), Poly Haven lighting environments (`CC0`), and Björn Ottosson's Okhsl implementation (`MIT`), alongside third-party crate notices listed in [`desktop/licenses.txt`](desktop/licenses.txt) (also viewable under *Help › Licences*). `crates/clip-core` is `GPL-3.0-or-later`, so redistributing binaries built from this workspace requires providing the corresponding combined source.
