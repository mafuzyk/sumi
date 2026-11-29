# `sumi-clip`

Imports CLIP STUDIO PAINT (`.clip`), Krita (`.kra`), and CLIP STUDIO PAINT colour set
(`.cls`, `.pcs`) files into Sumi's native types. Importing only reads the original file and never
writes or modifies foreign `.clip` or `.kra` documents.

## Public API

```rust
sumi_clip::import(path: &Path) -> Result<ImportedArtwork, ImportError>

sumi_clip::import_palettes(path: &Path) -> Result<Vec<ImportedPalette>, PaletteImportError>
sumi_clip::import_palettes_bytes(
    bytes: &[u8],
    file_name: Option<&str>,
) -> Result<Vec<ImportedPalette>, PaletteImportError>
```

`ImportedArtwork` carries the engine `Document`, canvas-sized premultiplied pixel buffers by layer
id, the artwork's name (the file's stem), and `ImportWarning`s for anything the native copy had to
rasterize, approximate, or skip. Content that cannot be decoded or exceeds device memory limits is
reported via `ImportError`.

`import_palettes` / `import_palettes_bytes` read CSP `.cls` colour set files and `.pcs` SQLite
colour set databases into `0xRRGGBB` swatch lists, bounded by a 64 MiB file/buffer ceiling.

A `.kra` import copies the archive once to a file in a private temporary directory and removes it
afterwards, so preflight validation and `clip-core::kra::KraDocument::open` read identical bytes.

## Artwork Mapping

| Foreign document | Native artwork |
| --- | --- |
| Canvas size and resolution | `Document` width, height, and dpi |
| CSP primary paper layer | Canvas background colour and visibility; extra paper layers import as `LayerKind::Paint` |
| Raster layers, bottom first | Paint layers with visibility, opacity, blend mode, offsets, and clipping |
| Glow blend modes | Native `ColorDodgeGlow` and `AddGlow`; unknown blend modes fall back to `Normal` with `ApproximatedBlend` |
| CSP folder / Krita group | Group layer after its children, with children linked by `parent` and `collapsed` preserved |
| Pass-through group at partial opacity / non-normal blend | Imported as an isolated `Normal` group with `GroupPassThroughApproximated` |
| Isolated group (`passthrough="0"`) with blending children | Rendered pass-through with `GroupIsolationLost` |
| Layer transparency mask (CSP / Krita) | Mask layer immediately above its parent, opaque grey coverage shifted by `(x, y)` |
| Group mask (enabled) | Group imported without its mask, reported with `GroupMaskNotRead` |
| Vector / clone / text / frame border layers | Rasterized pixels (or folder contents) with `RasterizedVector`, `RasterizedClone`, `RasterizedText`, or `RasterizedFrame` |
| Layer locks (`LayerLock` / `.kra` `locked`) | `alpha_lock`, `locked`, and `reference` mapped natively |
| `.kra` `inheritAlpha` | Mapped to `Layer::clipped` (`Unclipped` emitted if dropped by tree validation) |
| Unsupported adjustment / empty non-paint layers | Skipped cleanly with `SkippedAdjustment` / `SkippedLayer` |
| Embedded ICC profile (`.kra`) | Pixels read as sRGB; non-sRGB profile names reported via `ProfileNotApplied` |

## Preflight & Safety Limits

The parsers live in the read-only `clip-core` crate. `.kra` preflight inspects `maindoc.xml` and
each tiled stream's header and tile table before `KraDocument::open` allocates:

- rejects non-`RGBA` document/layer colour spaces, missing `nodetype`/`filename`/`uuid`, duplicate
  filenames, and broken clone references;
- enforces canvas size (`<= canvas_edge_most`), layer/mask buffer cap (`<= layer_cap_for`),
  1..=1024 tile sides, tile-table row counts, payload bounds, and deflate expansion ceilings (capped
  at `2 GiB`);
- reconciles the parsed tree by identity (`filename`, `kind`, `parent`) and visible masks against
  what `KraDocument::open` returned so no layer is silently dropped;
- turns non-fatal fidelity differences (hidden/extra/transform/filter masks, group masks, unknown
  blend modes, uncached file/generator layers, pass-through approximations) into explicit
  `ImportWarning`s rather than failing artwork migration.
