//! Portable JSON + compact `sumi-brush:v1:...` community recipe format so creators can share
//! custom brushes (parameters + optional custom tip/grain PNGs) via clipboard or `.sumibrush` files.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sumi_engine::brush::{Brush, Source};
use sumi_engine::studio::DRAWN;
use sumi_engine::textures::TEXTURE_SIZE;

use crate::brush_files::{decode_png, gray_square, sized_gray_png};
use crate::{CanvasSession, SourceKind};

/// Prefix for clipboard/community share codes (`sumi-brush:v1:<base64url>`).
pub const RECIPE_PREFIX: &str = "sumi-brush:v1:";

const MAX_RECIPE_INPUT_BYTES: usize = 4 * 1024 * 1024;
const RECIPE_VERSION: u32 = 1;

const EXTRA_RECIPE_KEYS: &[&str] = &[
    "spacing_jitter",
    "jitter_lateral",
    "jitter_linear",
    "falloff",
    "stabilization",
    "motion_filtering",
    "motion_expression",
    "pen_taper_pressure",
    "pen_taper_tip",
    "pen_tip_animation",
    "pen_taper_link",
    "touch_taper_tip",
    "touch_taper_link",
    "classic_taper",
    "relative_to_stroke",
    "count_jitter",
    "flip_x",
    "flip_y",
    "pressure_roundness",
    "tilt_roundness",
    "roundness_jitter_x",
    "roundness_jitter_y",
    "shape_filtering",
    "grain_movement",
    "grain_zoom",
    "grain_rotation",
    "grain_depth_min",
    "grain_depth_jitter",
    "grain_offset_jitter",
    "grain_blend",
    "grain_brightness",
    "grain_contrast",
    "grain_filtering",
    "wet_edges",
    "burnt_edges",
    "burnt_blend",
    "blend_mode",
    "luminance_blending",
    "alpha_threshold",
    "alpha_threshold_amount",
    "wet_dilution",
    "wet_charge",
    "wet_attack",
    "wet_grade",
    "wet_blur",
    "wet_blur_jitter",
    "wet_jitter",
    "stamp_hue",
    "stamp_saturation",
    "stamp_lightness",
    "stamp_darkness",
    "stamp_secondary",
    "stroke_hue",
    "stroke_saturation",
    "stroke_lightness",
    "stroke_darkness",
    "stroke_secondary",
    "pressure_hue",
    "pressure_saturation",
    "pressure_brightness",
    "pressure_secondary",
    "speed_size",
    "speed_opacity",
    "speed_spacing",
    "orient_to_screen",
];

/// Portable community brush definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SumiBrushRecipe {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub author: String,
    pub settings: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape_png_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain_png_b64: Option<String>,
}

const B64_URL_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_char(idx: u8) -> char {
    B64_URL_ALPHABET.get(idx as usize).copied().map_or('A', char::from)
}

fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

/// Encodes arbitrary bytes using unpadded URL-safe Base64 (RFC 4648).
pub(crate) fn base64url_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let a = u32::from(chunk.first().copied().unwrap_or(0));
        let b = u32::from(chunk.get(1).copied().unwrap_or(0));
        let c = u32::from(chunk.get(2).copied().unwrap_or(0));
        let triple = (a << 16) | (b << 8) | c;
        out.push(b64_char(((triple >> 18) & 0x3F) as u8));
        out.push(b64_char(((triple >> 12) & 0x3F) as u8));
        if chunk.len() > 1 {
            out.push(b64_char(((triple >> 6) & 0x3F) as u8));
        }
        if chunk.len() > 2 {
            out.push(b64_char((triple & 0x3F) as u8));
        }
    }
    out
}

/// Decodes unpadded or padded URL-safe Base64.
pub(crate) fn base64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if cleaned.len() % 4 == 1 {
        return Err("invalid base64 length".to_owned());
    }
    let mut out = Vec::with_capacity((cleaned.len() * 3) / 4);
    for chunk in cleaned.chunks(4) {
        let v0 = b64_val(*chunk.first().ok_or_else(|| "empty base64 chunk".to_owned())?)
            .ok_or_else(|| "invalid base64 character".to_owned())?;
        let v1 = b64_val(*chunk.get(1).ok_or_else(|| "truncated base64 chunk".to_owned())?)
            .ok_or_else(|| "invalid base64 character".to_owned())?;
        let v2 = match chunk.get(2) {
            Some(&ch) => Some(b64_val(ch).ok_or_else(|| "invalid base64 character".to_owned())?),
            None => None,
        };
        let v3 = match chunk.get(3) {
            Some(&ch) => Some(b64_val(ch).ok_or_else(|| "invalid base64 character".to_owned())?),
            None => None,
        };
        out.push((v0 << 2) | (v1 >> 4));
        if let Some(v2) = v2 {
            out.push((v1 << 4) | (v2 >> 2));
            if let Some(v3) = v3 {
                out.push((v2 << 6) | v3);
            }
        }
    }
    Ok(out)
}

fn recipe_settings_of(brush: &Brush) -> BTreeMap<String, f32> {
    let mut map = BTreeMap::new();
    for key in DRAWN.into_iter().chain(EXTRA_RECIPE_KEYS.iter().copied()) {
        let v = brush.setting(key);
        if v.is_finite() {
            map.insert(key.to_owned(), v);
        }
    }
    for (k, &v) in &brush.extra {
        if v.is_finite() {
            map.entry(k.clone()).or_insert(v);
        }
    }
    map
}

fn encode_source_png_b64(src: &Option<Source>) -> Option<String> {
    let src = src.as_ref()?;
    let side = TEXTURE_SIZE as u32;
    if src.pixels.len() != (side * side) as usize {
        return None;
    }
    let png = sized_gray_png(side, side, &src.pixels);
    (!png.is_empty()).then(|| base64url_encode(&png))
}

fn decode_source_png_b64(b64: &str) -> Result<Vec<u8>, String> {
    let png_bytes = base64url_decode(b64)?;
    let (w, h, channels, buf) = decode_png(&png_bytes).ok_or_else(|| "invalid PNG image in brush recipe".to_owned())?;
    Ok(gray_square((w, h, channels), &buf, false, TEXTURE_SIZE))
}

impl SumiBrushRecipe {
    /// Builds a recipe from an existing [`Brush`].
    pub fn from_brush(brush: &Brush) -> Self {
        Self {
            version: RECIPE_VERSION,
            name: brush.name.clone(),
            author: brush.author.as_ref().map_or_else(String::new, |a| a.name.clone()),
            settings: recipe_settings_of(brush),
            shape_png_b64: encode_source_png_b64(&brush.shape.source),
            grain_png_b64: encode_source_png_b64(&brush.grain.source),
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn to_share_code(&self) -> Result<String, String> {
        let compact = serde_json::to_string(self).map_err(|e| e.to_string())?;
        Ok(format!("{RECIPE_PREFIX}{}", base64url_encode(compact.as_bytes())))
    }

    /// Parses either a `sumi-brush:v1:...` share code or raw JSON.
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("empty brush recipe".to_owned());
        }
        if trimmed.len() > MAX_RECIPE_INPUT_BYTES {
            return Err("brush recipe exceeds size limit".to_owned());
        }
        let json_str = if let Some(rest) = trimmed.strip_prefix(RECIPE_PREFIX) {
            let decoded = base64url_decode(rest)?;
            String::from_utf8(decoded).map_err(|_| "recipe payload is not UTF-8".to_owned())?
        } else {
            trimmed.to_owned()
        };
        let recipe: Self = serde_json::from_str(&json_str).map_err(|e| format!("invalid recipe JSON: {e}"))?;
        if recipe.version != RECIPE_VERSION {
            return Err(format!("unsupported brush recipe version {}", recipe.version));
        }
        Ok(recipe)
    }

    /// Converts this recipe into a ready-to-paint [`Brush`].
    pub fn into_brush(&self) -> Result<Brush, String> {
        let mut brush = Brush::round_pen();
        let clean_name = self.name.trim();
        if !clean_name.is_empty() {
            brush.name = clean_name.to_owned();
        }
        let clean_author = self.author.trim();
        if !clean_author.is_empty() {
            brush.author = Some(sumi_engine::brush::Author {
                name: clean_author.to_owned(),
                picture: None,
                signature: None,
            });
        }
        for (k, &v) in &self.settings {
            if v.is_finite() {
                brush.set_setting(k, v);
            }
        }
        if let Some(b64) = &self.shape_png_b64 {
            let pixels = decode_source_png_b64(b64)?;
            brush.shape.source = Source::new(pixels);
            brush.shape.image = None;
        }
        if let Some(b64) = &self.grain_png_b64 {
            let pixels = decode_source_png_b64(b64)?;
            brush.grain.source = Source::new(pixels);
            brush.grain.image = None;
        }
        Ok(brush)
    }
}

/// Parses raw bytes from a `.sumibrush` file (JSON or `sumi-brush:v1:...` share code) into a
/// [`Brush`] for library import.
pub(crate) fn brush_from_recipe_bytes(bytes: &[u8]) -> Option<Brush> {
    if bytes.len() > MAX_RECIPE_INPUT_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let trimmed = text.trim();
    if !(trimmed.starts_with(RECIPE_PREFIX) || trimmed.starts_with('{')) {
        return None;
    }
    SumiBrushRecipe::parse(trimmed).ok()?.into_brush().ok()
}

impl CanvasSession {
    /// Serializes the open studio brush into a compact community share code (`sumi-brush:v1:...`).
    pub fn export_studio_recipe_code(&self) -> Option<String> {
        let mut st = self.shared.lock();
        let brush = st.studio_brush()?;
        SumiBrushRecipe::from_brush(brush).to_share_code().ok()
    }

    /// Serializes the open studio brush as pretty JSON for `.sumibrush` files.
    pub fn export_studio_recipe_json(&self) -> Option<String> {
        let mut st = self.shared.lock();
        let brush = st.studio_brush()?;
        SumiBrushRecipe::from_brush(brush).to_json().ok()
    }

    /// Parses and applies a community recipe (`sumi-brush:v1:...` or JSON) onto the open studio
    /// brush, returning the recipe name.
    pub fn apply_studio_recipe(&self, input: &str) -> Result<String, String> {
        let recipe = SumiBrushRecipe::parse(input)?;
        let shape_pixels = recipe.shape_png_b64.as_deref().map(decode_source_png_b64).transpose()?;
        let grain_pixels = recipe.grain_png_b64.as_deref().map(decode_source_png_b64).transpose()?;

        {
            let mut st = self.shared.lock();
            if st.studio_brush().is_none() {
                return Err("no brush open in studio".to_owned());
            }
        }
        if !recipe.name.trim().is_empty() {
            let _ = self.set_studio_name(recipe.name.clone());
        }
        for (k, &v) in &recipe.settings {
            if v.is_finite() {
                self.set_studio_setting(k.clone(), v);
            }
        }
        if let Some(pixels) = shape_pixels {
            let _ = self.set_studio_source(SourceKind::Shape, pixels);
        }
        if let Some(pixels) = grain_pixels {
            let _ = self.set_studio_source(SourceKind::Grain, pixels);
        }
        Ok(recipe.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush_creator::{ProceduralTipKind, ProceduralTipSpec};

    #[test]
    fn base64url_round_trips_arbitrary_bytes() {
        for payload in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"sumi-brush:v1:hello-world!",
            &[0, 1, 2, 254, 255, 128, 64, 33],
        ] {
            let enc = base64url_encode(payload);
            let dec = base64url_decode(&enc).expect("valid base64url");
            assert_eq!(dec.as_slice(), payload);
        }
        assert!(base64url_decode("abcde").is_err(), "length % 4 == 1 is invalid");
        assert!(base64url_decode("ab$d").is_err(), "non-base64 char rejected");
    }

    #[test]
    fn recipe_round_trips_share_code_json_and_custom_tip_png() {
        let session = CanvasSession::new(256, 256);
        let _ = session.studio_begin();
        let _ = session.set_studio_name("Manga Nib 01".to_owned());
        assert!(session.apply_procedural_tip(ProceduralTipSpec {
            kind: ProceduralTipKind::HollowRing,
            hardness: 0.95,
            aspect: 0.5,
            inner_hole: 0.65,
            count: 8,
        }));
        session.set_studio_setting("wet_edges".to_owned(), 0.42);
        session.set_studio_setting("spacing".to_owned(), 0.27);

        let code = session.export_studio_recipe_code().expect("share code exports");
        assert!(code.starts_with(RECIPE_PREFIX));
        let json = session.export_studio_recipe_json().expect("json exports");

        let parsed_code = SumiBrushRecipe::parse(&code).expect("code parses");
        let parsed_json = SumiBrushRecipe::parse(&json).expect("json parses");
        assert_eq!(parsed_code.name, "Manga Nib 01");
        assert_eq!(parsed_code.settings, parsed_json.settings);
        assert!(parsed_code.shape_png_b64.is_some());

        // Apply onto a clean session and confirm settings & tip pixels arrive intact.
        let expected_tip = session.studio_source(SourceKind::Shape);
        session.studio_end(false);

        let target = CanvasSession::new(256, 256);
        let _ = target.studio_begin();
        let name = target.apply_studio_recipe(&code).expect("recipe applies");
        assert_eq!(name, "Manga Nib 01");
        let vals = target.studio_settings(vec!["wet_edges".into(), "spacing".into()]);
        assert!((vals[0] - 0.42).abs() < 1e-4);
        assert!((vals[1] - 0.27).abs() < 1e-4);
        assert_eq!(target.studio_source(SourceKind::Shape), expected_tip);
        target.studio_end(false);

        // Library import helper also constructs a valid Brush from bytes.
        let imported = brush_from_recipe_bytes(code.as_bytes()).expect("recipe bytes decode to Brush");
        assert_eq!(imported.name, "Manga Nib 01");
        assert!((imported.setting("wet_edges") - 0.42).abs() < 1e-4);
    }

    #[test]
    fn recipe_parser_rejects_malformed_inputs() {
        assert!(SumiBrushRecipe::parse("").is_err());
        assert!(SumiBrushRecipe::parse("not json or code").is_err());
        assert!(SumiBrushRecipe::parse("sumi-brush:v1:!!!").is_err());
        assert!(SumiBrushRecipe::parse(r#"{"version":99,"name":"x","settings":{}}"#).is_err());
    }
}
