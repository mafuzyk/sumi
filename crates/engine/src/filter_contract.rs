//! Shared filter contract: stable filter identifiers, parameter schemas, bounds, defaults,
//! validation, spatial footprints (for incremental tile/dirty-rect invalidation), and
//! non-destructive adjustment-layer capabilities.

/// Coarse filter category for UI grouping and discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterCategory {
    ColorCorrection,
    Blur,
    Stylize,
    Distortion,
    Pixelate,
    Manga,
}

/// Spatial reach of a filter, used by the compositor to determine dirty-rect expansion and
/// incremental cache invalidation bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterFootprint {
    /// Pixel-local transformation (output at `(x, y)` depends only on `(x, y)`).
    Point,
    /// Local neighborhood up to `radius_px` canvas pixels around `(x, y)`.
    RadiusPx(u32),
    /// Global or spatially varying effect that may sample arbitrarily across the canvas.
    Global,
}

impl FilterFootprint {
    /// Number of pixels by which a dirty rectangle must expand for exact incremental evaluation,
    /// or `None` when the entire canvas must be re-evaluated.
    pub const fn expand_px(self) -> Option<u32> {
        match self {
            Self::Point => Some(0),
            Self::RadiusPx(r) => Some(r),
            Self::Global => None,
        }
    }
}

/// Parameter value domain and UI bounds for a single filter parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterParamKind {
    Float { min: f32, max: f32, default: f32, unit: &'static str },
    Int { min: i32, max: i32, default: i32, unit: &'static str },
    Bool { default: bool },
    ColorRgb { default: [f32; 3] },
}

/// Metadata for one parameter in a [`FilterDescriptor`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterParamSchema {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FilterParamKind,
}

/// Runtime capabilities declared by a filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterCapabilities {
    pub supports_mask: bool,
    pub supports_selection: bool,
    pub supports_adjustment_layer: bool,
    pub paintable: bool,
    pub gpu_accelerated: bool,
}

/// Complete, stable descriptor for a built-in Sumi filter or adjustment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterDescriptor {
    /// Stable reverse-DNS / snake_case identifier persisted in documents and presets.
    pub id: &'static str,
    pub name: &'static str,
    pub category: FilterCategory,
    pub footprint: FilterFootprint,
    pub capabilities: FilterCapabilities,
    pub params: &'static [FilterParamSchema],
}

/// Concrete parameter value validated against a [`FilterParamSchema`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterValue {
    Float(f32),
    Int(i32),
    Bool(bool),
    ColorRgb([f32; 3]),
}

/// Validation failure returned by [`validate_param`].
#[derive(Clone, Debug, PartialEq)]
pub enum FilterValidationError {
    UnknownFilter(String),
    UnknownParam { filter: &'static str, key: String },
    TypeMismatch { filter: &'static str, key: &'static str },
    NonFinite { filter: &'static str, key: &'static str },
    OutOfRange { filter: &'static str, key: &'static str },
}

const POINT_ADJ: FilterCapabilities = FilterCapabilities {
    supports_mask: true,
    supports_selection: true,
    supports_adjustment_layer: true,
    paintable: true,
    gpu_accelerated: true,
};

const FILTER_ONLY: FilterCapabilities = FilterCapabilities {
    supports_mask: true,
    supports_selection: true,
    supports_adjustment_layer: false,
    paintable: true,
    gpu_accelerated: true,
};

const HSB_PARAMS: &[FilterParamSchema] = &[
    FilterParamSchema {
        key: "hue",
        label: "Hue",
        kind: FilterParamKind::Float { min: -1.0, max: 1.0, default: 0.0, unit: "" },
    },
    FilterParamSchema {
        key: "saturation",
        label: "Saturation",
        kind: FilterParamKind::Float { min: 0.0, max: 2.0, default: 1.0, unit: "" },
    },
    FilterParamSchema {
        key: "brightness",
        label: "Brightness",
        kind: FilterParamKind::Float { min: -1.0, max: 1.0, default: 0.0, unit: "" },
    },
];

const BRIGHTNESS_CONTRAST_PARAMS: &[FilterParamSchema] = &[
    FilterParamSchema {
        key: "brightness",
        label: "Brightness",
        kind: FilterParamKind::Float { min: -1.0, max: 1.0, default: 0.0, unit: "" },
    },
    FilterParamSchema {
        key: "contrast",
        label: "Contrast",
        kind: FilterParamKind::Float { min: -1.0, max: 1.0, default: 0.0, unit: "" },
    },
];

const LEVELS_PARAMS: &[FilterParamSchema] = &[
    FilterParamSchema {
        key: "in_black",
        label: "Black Point",
        kind: FilterParamKind::Float { min: 0.0, max: 0.99, default: 0.0, unit: "" },
    },
    FilterParamSchema {
        key: "in_white",
        label: "White Point",
        kind: FilterParamKind::Float { min: 0.01, max: 1.0, default: 1.0, unit: "" },
    },
    FilterParamSchema {
        key: "gamma",
        label: "Gamma",
        kind: FilterParamKind::Float { min: 0.1, max: 10.0, default: 1.0, unit: "" },
    },
    FilterParamSchema {
        key: "out_black",
        label: "Output Black",
        kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 0.0, unit: "" },
    },
    FilterParamSchema {
        key: "out_white",
        label: "Output White",
        kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 1.0, unit: "" },
    },
];

const GRAYSCALE_PARAMS: &[FilterParamSchema] = &[FilterParamSchema {
    key: "amount",
    label: "Amount",
    kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 1.0, unit: "" },
}];

const INVERT_PARAMS: &[FilterParamSchema] = &[FilterParamSchema {
    key: "amount",
    label: "Amount",
    kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 1.0, unit: "" },
}];

const POSTERIZE_PARAMS: &[FilterParamSchema] = &[FilterParamSchema {
    key: "levels",
    label: "Levels",
    kind: FilterParamKind::Int { min: 2, max: 32, default: 6, unit: "" },
}];

const DROP_SHADOW_PARAMS: &[FilterParamSchema] = &[
    FilterParamSchema {
        key: "offset_x",
        label: "Offset X",
        kind: FilterParamKind::Float { min: -256.0, max: 256.0, default: 8.0, unit: "px" },
    },
    FilterParamSchema {
        key: "offset_y",
        label: "Offset Y",
        kind: FilterParamKind::Float { min: -256.0, max: 256.0, default: 8.0, unit: "px" },
    },
    FilterParamSchema {
        key: "blur",
        label: "Blur",
        kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 0.15, unit: "" },
    },
    FilterParamSchema {
        key: "opacity",
        label: "Opacity",
        kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 0.65, unit: "" },
    },
    FilterParamSchema { key: "color", label: "Color", kind: FilterParamKind::ColorRgb { default: [0.0, 0.0, 0.0] } },
    FilterParamSchema { key: "glow", label: "Outer Glow", kind: FilterParamKind::Bool { default: false } },
];

const MOSAIC_PARAMS: &[FilterParamSchema] = &[FilterParamSchema {
    key: "cell_size",
    label: "Cell Size",
    kind: FilterParamKind::Float { min: 2.0, max: 256.0, default: 16.0, unit: "px" },
}];

const FOCUS_LINES_PARAMS: &[FilterParamSchema] = &[
    FilterParamSchema {
        key: "density",
        label: "Density",
        kind: FilterParamKind::Float { min: 0.05, max: 1.0, default: 0.45, unit: "" },
    },
    FilterParamSchema {
        key: "inner_radius",
        label: "Inner Radius",
        kind: FilterParamKind::Float { min: 0.05, max: 0.95, default: 0.35, unit: "" },
    },
    FilterParamSchema {
        key: "thickness",
        label: "Thickness",
        kind: FilterParamKind::Float { min: 0.05, max: 1.0, default: 0.35, unit: "" },
    },
    FilterParamSchema {
        key: "opacity",
        label: "Opacity",
        kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 0.9, unit: "" },
    },
    FilterParamSchema { key: "color", label: "Color", kind: FilterParamKind::ColorRgb { default: [0.0, 0.0, 0.0] } },
    FilterParamSchema { key: "radial", label: "Radial", kind: FilterParamKind::Bool { default: true } },
];

const AMOUNT_PARAM: &[FilterParamSchema] = &[FilterParamSchema {
    key: "amount",
    label: "Amount",
    kind: FilterParamKind::Float { min: 0.0, max: 1.0, default: 0.5, unit: "" },
}];

/// Complete built-in filter registry.
pub const BUILTIN_FILTERS: &[FilterDescriptor] = &[
    FilterDescriptor {
        id: "sumi.hsb",
        name: "Hue, Saturation, Brightness",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: HSB_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.brightness_contrast",
        name: "Brightness / Contrast",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: BRIGHTNESS_CONTRAST_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.levels",
        name: "Levels",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: LEVELS_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.color_balance",
        name: "Color Balance",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: &[],
    },
    FilterDescriptor {
        id: "sumi.curves",
        name: "Curves",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: &[],
    },
    FilterDescriptor {
        id: "sumi.grayscale",
        name: "Grayscale",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: GRAYSCALE_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.invert",
        name: "Invert",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: INVERT_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.posterize",
        name: "Posterize",
        category: FilterCategory::Stylize,
        footprint: FilterFootprint::Point,
        capabilities: POINT_ADJ,
        params: POSTERIZE_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.gradient_map",
        name: "Gradient Map",
        category: FilterCategory::ColorCorrection,
        footprint: FilterFootprint::Point,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.gaussian_blur",
        name: "Gaussian Blur",
        category: FilterCategory::Blur,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.motion_blur",
        name: "Motion Blur",
        category: FilterCategory::Blur,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.perspective_blur",
        name: "Perspective Blur",
        category: FilterCategory::Blur,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.sharpen",
        name: "Sharpen",
        category: FilterCategory::Stylize,
        footprint: FilterFootprint::RadiusPx(1),
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.noise",
        name: "Noise",
        category: FilterCategory::Stylize,
        footprint: FilterFootprint::Point,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.bloom",
        name: "Bloom",
        category: FilterCategory::Stylize,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.glitch",
        name: "Glitch",
        category: FilterCategory::Distortion,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.halftone",
        name: "Halftone",
        category: FilterCategory::Manga,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.chromatic_aberration",
        name: "Chromatic Aberration",
        category: FilterCategory::Distortion,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: AMOUNT_PARAM,
    },
    FilterDescriptor {
        id: "sumi.drop_shadow",
        name: "Drop Shadow / Glow",
        category: FilterCategory::Stylize,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: DROP_SHADOW_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.mosaic",
        name: "Mosaic",
        category: FilterCategory::Pixelate,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: MOSAIC_PARAMS,
    },
    FilterDescriptor {
        id: "sumi.focus_lines",
        name: "Speed / Focus Lines",
        category: FilterCategory::Manga,
        footprint: FilterFootprint::Global,
        capabilities: FILTER_ONLY,
        params: FOCUS_LINES_PARAMS,
    },
];

/// Finds a built-in filter descriptor by its stable ID.
pub fn find_filter(id: &str) -> Option<&'static FilterDescriptor> {
    BUILTIN_FILTERS.iter().find(|f| f.id == id)
}

/// Validates a parameter value against the schema declared by filter `id`.
pub fn validate_param(id: &str, key: &str, value: FilterValue) -> Result<(), FilterValidationError> {
    let desc = find_filter(id).ok_or_else(|| FilterValidationError::UnknownFilter(id.to_owned()))?;
    let param = desc
        .params
        .iter()
        .find(|p| p.key == key)
        .ok_or_else(|| FilterValidationError::UnknownParam { filter: desc.id, key: key.to_owned() })?;
    match (param.kind, value) {
        (FilterParamKind::Float { min, max, .. }, FilterValue::Float(v)) => {
            if !v.is_finite() {
                return Err(FilterValidationError::NonFinite { filter: desc.id, key: param.key });
            }
            if v < min || v > max {
                return Err(FilterValidationError::OutOfRange { filter: desc.id, key: param.key });
            }
            Ok(())
        }
        (FilterParamKind::Int { min, max, .. }, FilterValue::Int(v)) => {
            if v < min || v > max {
                return Err(FilterValidationError::OutOfRange { filter: desc.id, key: param.key });
            }
            Ok(())
        }
        (FilterParamKind::Bool { .. }, FilterValue::Bool(_)) => Ok(()),
        (FilterParamKind::ColorRgb { .. }, FilterValue::ColorRgb(rgb)) => {
            if !rgb.into_iter().all(f32::is_finite) {
                return Err(FilterValidationError::NonFinite { filter: desc.id, key: param.key });
            }
            if rgb.into_iter().any(|c| !(0.0..=1.0).contains(&c)) {
                return Err(FilterValidationError::OutOfRange { filter: desc.id, key: param.key });
            }
            Ok(())
        }
        _ => Err(FilterValidationError::TypeMismatch { filter: desc.id, key: param.key }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn builtin_filter_ids_are_unique_and_validate_bounds() {
        let mut ids = HashSet::new();
        for f in BUILTIN_FILTERS {
            assert!(ids.insert(f.id), "duplicate filter id {}", f.id);
            assert!(!f.name.is_empty());
        }
        assert!(validate_param("sumi.levels", "gamma", FilterValue::Float(1.5)).is_ok());
        assert_eq!(
            validate_param("sumi.levels", "gamma", FilterValue::Float(f32::NAN)),
            Err(FilterValidationError::NonFinite { filter: "sumi.levels", key: "gamma" })
        );
        assert_eq!(
            validate_param("sumi.levels", "gamma", FilterValue::Float(99.0)),
            Err(FilterValidationError::OutOfRange { filter: "sumi.levels", key: "gamma" })
        );
        assert_eq!(
            validate_param("sumi.posterize", "levels", FilterValue::Int(1)),
            Err(FilterValidationError::OutOfRange { filter: "sumi.posterize", key: "levels" })
        );
        assert!(validate_param("sumi.posterize", "levels", FilterValue::Int(6)).is_ok());
        assert_eq!(find_filter("sumi.hsb").map(|f| f.footprint.expand_px()), Some(Some(0)));
        assert_eq!(find_filter("sumi.sharpen").map(|f| f.footprint.expand_px()), Some(Some(1)));
    }
}
