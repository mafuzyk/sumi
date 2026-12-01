//! Importing CLIP STUDIO PAINT colour sets (`.cls` and `.pcs`).
//!
//! The parser lives in `clip-core::colorset`; this module enforces a file-size ceiling and turns
//! CSP's sets into Sumi's `0xRRGGBB` swatch lists.

use std::fs;
use std::io::Write;
use std::path::Path;

use clip_core::colorset::{ColorSet, load_cls, load_pcs, parse_cls};

/// The largest palette file this importer reads: 64 MiB covers real CSP `.cls`/`.pcs` colour sets
/// by orders of magnitude while bounding memory before loading.
const MAX_PALETTE_BYTES: u64 = 64 << 20;

/// Magic header of a standalone `.cls` colour set file.
const CLS_MAGIC: &[u8] = b"SLCC";

/// Magic header of a `.pcs` SQLite colour set database.
const PCS_MAGIC: &[u8] = b"SQLite format 3\0";

/// One colour set imported from a `.cls` or `.pcs` file (`0xRRGGBB` colours).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPalette {
    pub name: String,
    pub colors: Vec<u32>,
}

/// Why a CSP palette file could not be read into Sumi swatches.
#[derive(Debug, thiserror::Error)]
pub enum PaletteImportError {
    #[error("{0}")]
    Unreadable(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("the palette file holds no colours")]
    Empty,
}

/// Imports one `.cls` colour set or every set inside a `.pcs` SQLite database from `path`.
pub fn import_palettes(path: &Path) -> Result<Vec<ImportedPalette>, PaletteImportError> {
    let meta = fs::metadata(path)
        .map_err(|error| PaletteImportError::Unreadable(format!("reading {}: {error}", path.display())))?;
    if !meta.is_file() {
        return Err(PaletteImportError::Unreadable(format!("{} is not a regular file", path.display())));
    }
    if meta.len() > MAX_PALETTE_BYTES {
        return Err(PaletteImportError::Unreadable(format!(
            "{} is {} bytes, over the {MAX_PALETTE_BYTES}-byte limit",
            path.display(),
            meta.len()
        )));
    }
    let ext = extension_lower(path);
    let sets = match ext.as_str() {
        "cls" => vec![load_cls(path).map_err(|e| PaletteImportError::Unreadable(e.to_string()))?],
        "pcs" => load_pcs(path).map_err(|e| PaletteImportError::Unreadable(e.to_string()))?,
        other => {
            return Err(PaletteImportError::Unsupported(format!("unsupported CSP palette extension {other:?}")));
        }
    };
    convert_sets(sets)
}

/// Imports CSP colour sets already loaded into `bytes`, using `file_name` (when available) or file
/// magic bytes to detect `.cls` vs `.pcs`.
pub fn import_palettes_bytes(
    bytes: &[u8],
    file_name: Option<&str>,
) -> Result<Vec<ImportedPalette>, PaletteImportError> {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if len > MAX_PALETTE_BYTES {
        return Err(PaletteImportError::Unreadable(format!(
            "palette buffer is {len} bytes, over the {MAX_PALETTE_BYTES}-byte limit"
        )));
    }
    let ext = file_name.map(Path::new).map(extension_lower).unwrap_or_default();
    let fallback = file_name
        .and_then(|name| Path::new(name).file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "Color set".to_owned());

    let sets = if ext == "cls" || (ext.is_empty() && bytes.starts_with(CLS_MAGIC)) {
        vec![parse_cls(bytes, &fallback).map_err(|e| PaletteImportError::Unreadable(e.to_string()))?]
    } else if ext == "pcs" || (ext.is_empty() && bytes.starts_with(PCS_MAGIC)) {
        let mut tmp = tempfile::Builder::new()
            .prefix("sumi-pcs-")
            .suffix(".pcs")
            .tempfile()
            .map_err(|e| PaletteImportError::Unreadable(format!("creating temp file: {e}")))?;
        tmp.write_all(bytes)
            .and_then(|()| tmp.flush())
            .map_err(|e| PaletteImportError::Unreadable(format!("writing temp file: {e}")))?;
        load_pcs(tmp.path()).map_err(|e| PaletteImportError::Unreadable(e.to_string()))?
    } else {
        return Err(PaletteImportError::Unsupported("not a .cls or .pcs colour set".to_owned()));
    };
    convert_sets(sets)
}

fn convert_sets(sets: Vec<ColorSet>) -> Result<Vec<ImportedPalette>, PaletteImportError> {
    let palettes: Vec<ImportedPalette> = sets
        .into_iter()
        .filter(|set| !set.colors.is_empty())
        .map(|set| {
            let trimmed = set.name.trim();
            let name = if trimmed.is_empty() { "Color set".to_owned() } else { trimmed.to_owned() };
            let colors = set
                .colors
                .into_iter()
                .map(|[r, g, b, _a]| (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
                .collect();
            ImportedPalette { name, colors }
        })
        .collect();
    if palettes.is_empty() {
        return Err(PaletteImportError::Empty);
    }
    Ok(palettes)
}

fn extension_lower(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_cls(name: &str, rgbas: &[[u8; 4]]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"SLCC");
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&42u32.to_le_bytes());
        let name_bytes = name.as_bytes();
        data.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        data.extend_from_slice(name_bytes);
        let pad_len = 52usize.saturating_sub(data.len());
        data.extend(std::iter::repeat_n(0_u8, pad_len));
        for rgba in rgbas {
            data.extend_from_slice(&8u32.to_le_bytes());
            data.extend_from_slice(rgba);
            data.extend_from_slice(&0u32.to_le_bytes());
        }
        data
    }

    fn synthetic_pcs() -> Vec<u8> {
        let mut buf = vec![0_u8; 1024];
        let spans: &[(usize, &[u8])] = &[
            (
                0x00,
                &[
                    83, 81, 76, 105, 116, 101, 32, 102, 111, 114, 109, 97, 116, 32, 51, 0, 2, 0, 1, 1, 0, 64, 32, 32,
                    0, 0, 0, 2, 0, 0, 0, 2,
                ],
            ),
            (0x2b, &[1, 0, 0, 0, 4]),
            (0x3b, &[1]),
            (0x5f, &[2, 0, 46, 153, 177, 13, 0, 0, 0, 1, 1, 113, 0, 1, 113]),
            (
                0x171,
                &[
                    129, 12, 1, 7, 23, 29, 29, 1, 129, 107, 116, 97, 98, 108, 101, 99, 111, 108, 111, 114, 115, 101,
                    116, 99, 111, 108, 111, 114, 115, 101, 116, 2, 67, 82, 69, 65, 84, 69, 32, 84, 65, 66, 76, 69, 32,
                    99, 111, 108, 111, 114, 115, 101, 116, 32, 40, 95, 80, 87, 95, 73, 68, 32, 73, 78, 84, 69, 71, 69,
                    82, 32, 80, 82, 73, 77, 65, 82, 89, 32, 75, 69, 89, 44, 32, 99, 111, 108, 111, 114, 115, 101, 116,
                    105, 110, 100, 101, 120, 32, 73, 78, 84, 69, 71, 69, 82, 44, 32, 99, 111, 108, 111, 114, 115, 101,
                    116, 110, 97, 109, 101, 32, 84, 69, 88, 84, 44, 32, 99, 111, 108, 111, 114, 115, 101, 116, 100, 97,
                    116, 97, 32, 66, 76, 79, 66, 41, 13, 0, 0, 0, 1, 1, 195, 0, 1, 195,
                ],
            ),
            (
                0x3c3,
                &[
                    59, 1, 5, 0, 8, 27, 106, 73, 110, 107, 32, 83, 101, 116, 0, 0, 0, 2, 0, 0, 0, 6, 83, 104, 97, 100,
                    111, 119, 16, 16, 16, 16, 32, 32, 32, 32, 48, 48, 48, 48, 0, 0, 0, 0, 3, 83, 107, 121, 170, 170,
                    170, 170, 187, 187, 187, 187, 204, 204, 204, 204,
                ],
            ),
        ];
        for (start, slice) in spans {
            buf[*start..*start + slice.len()].copy_from_slice(slice);
        }
        buf
    }

    #[test]
    fn imports_cls_bytes_and_path() {
        let bytes = synthetic_cls("Sketch", &[[0x12, 0x34, 0x56, 0xFF], [0xFE, 0xDC, 0xBA, 0xFF]]);
        let from_bytes = import_palettes_bytes(&bytes, Some("sketch.cls")).expect("cls bytes");
        assert_eq!(from_bytes, vec![ImportedPalette { name: "Sketch".to_owned(), colors: vec![0x123456, 0xFEDCBA] }]);
        // Magic detection without extension
        let by_magic = import_palettes_bytes(&bytes, None).expect("cls magic");
        assert_eq!(by_magic, from_bytes);

        let mut tmp = tempfile::Builder::new().suffix(".cls").tempfile().expect("tmp");
        tmp.write_all(&bytes).and_then(|()| tmp.flush()).expect("write");
        let from_path = import_palettes(tmp.path()).expect("cls path");
        assert_eq!(from_path, from_bytes);
    }

    #[test]
    fn imports_pcs_bytes_and_path() {
        let bytes = synthetic_pcs();
        let from_bytes = import_palettes_bytes(&bytes, Some("default.pcs")).expect("pcs bytes");
        assert_eq!(from_bytes, vec![ImportedPalette { name: "Ink Set".to_owned(), colors: vec![0x102030, 0xAABBCC] }]);
        let by_magic = import_palettes_bytes(&bytes, None).expect("pcs magic");
        assert_eq!(by_magic, from_bytes);

        let mut tmp = tempfile::Builder::new().suffix(".pcs").tempfile().expect("tmp");
        tmp.write_all(&bytes).and_then(|()| tmp.flush()).expect("write");
        let from_path = import_palettes(tmp.path()).expect("pcs path");
        assert_eq!(from_path, from_bytes);
    }

    #[test]
    fn rejects_unrelated_bytes_as_unsupported() {
        assert!(matches!(
            import_palettes_bytes(b"\x89PNG\r\n\x1a\n", Some("photo.png")),
            Err(PaletteImportError::Unsupported(_))
        ));
    }
}
