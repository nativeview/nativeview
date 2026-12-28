//! Badge corner placement geometry, optical icon alignment offsets, and optical logo height
//! equalization (`LogoOpticalRow`).
//!
//! All calculations are pure, deterministic, `Copy`, NaN/inverted-bound safe, and strictly
//! zero-allocation.

/// Anchor corner for an overlaid badge on an icon, avatar, or control, unified onto
/// [`nativeview_tables::shape::Corner`].
pub type BadgeCorner = nativeview_tables::shape::Corner;

/// Configuration for [`compute_badge_anchor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BadgePlacementConfig {
    /// Target corner (in LTR logical space when `logical_rtl` is `true`).
    pub corner: BadgeCorner,
    /// When `true`, anchors along the circular perimeter (`14.64%` inset from each edge, i.e.
    /// `45°` on the circle) instead of the outer square corner so badges hug circular avatars.
    pub circular_target: bool,
    /// When `true`, mirrors horizontal corners automatically in RTL layouts.
    pub logical_rtl: bool,
    /// Additional radial inset in logical pixels (positive moves inward, negative outward).
    pub inset_px: f32,
}

impl Default for BadgePlacementConfig {
    #[inline]
    fn default() -> Self {
        Self::CART
    }
}

impl BadgePlacementConfig {
    /// Preset for rectangular icons & action buttons (cart / bell count at `TopRight`).
    pub const CART: Self = Self {
        corner: BadgeCorner::TopRight,
        circular_target: false,
        logical_rtl: true,
        inset_px: 0.0,
    };

    /// Preset for circular person avatars (presence / verified badge at `BottomRight` on the
    /// circular perimeter so faces stay unobstructed).
    pub const AVATAR: Self = Self {
        corner: BadgeCorner::BottomRight,
        circular_target: true,
        logical_rtl: true,
        inset_px: 0.0,
    };
}

/// Computed absolute anchor insets and centering translation percentages for a badge overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BadgeAnchorOffset {
    /// Optional `top` inset in logical pixels.
    pub top: Option<f32>,
    /// Optional `right` inset in logical pixels.
    pub right: Option<f32>,
    /// Optional `bottom` inset in logical pixels.
    pub bottom: Option<f32>,
    /// Optional `left` inset in logical pixels.
    pub left: Option<f32>,
    /// Horizontal self-centering translation (`+50%` on right edges, `-50%` on left edges).
    pub translate_x_pct: f32,
    /// Vertical self-centering translation (`-50%` on top edges, `+50%` on bottom edges).
    pub translate_y_pct: f32,
}

/// Circle 45° corner inset factor: `(1 - sqrt(2)/2) / 2 ≈ 0.1464466`.
const CIRCLE_CORNER_INSET_RATIO: f32 = 0.146_446_6;

/// Computes exact badge anchor coordinates for a target of `(target_w, target_h)` logical pixels.
///
/// Strictly zero-allocation and NaN-safe.
#[inline]
pub fn compute_badge_anchor(
    target_w: f32,
    target_h: f32,
    config: BadgePlacementConfig,
    rtl: bool,
) -> BadgeAnchorOffset {
    let w = if target_w.is_finite() && target_w > 0.0 {
        target_w
    } else {
        0.0
    };
    let h = if target_h.is_finite() && target_h > 0.0 {
        target_h
    } else {
        0.0
    };
    let inset = if config.inset_px.is_finite() {
        config.inset_px
    } else {
        0.0
    };
    let (dx, dy) = if config.circular_target {
        (
            w * CIRCLE_CORNER_INSET_RATIO + inset,
            h * CIRCLE_CORNER_INSET_RATIO + inset,
        )
    } else {
        (inset, inset)
    };
    let resolved = if config.logical_rtl {
        config.corner.resolve_for_rtl(rtl)
    } else {
        config.corner
    };

    match resolved {
        BadgeCorner::TopRight => BadgeAnchorOffset {
            top: Some(dy),
            right: Some(dx),
            bottom: None,
            left: None,
            translate_x_pct: 50.0,
            translate_y_pct: -50.0,
        },
        BadgeCorner::BottomRight => BadgeAnchorOffset {
            top: None,
            right: Some(dx),
            bottom: Some(dy),
            left: None,
            translate_x_pct: 50.0,
            translate_y_pct: 50.0,
        },
        BadgeCorner::TopLeft => BadgeAnchorOffset {
            top: Some(dy),
            right: None,
            bottom: None,
            left: Some(dx),
            translate_x_pct: -50.0,
            translate_y_pct: -50.0,
        },
        BadgeCorner::BottomLeft => BadgeAnchorOffset {
            top: None,
            right: None,
            bottom: Some(dy),
            left: Some(dx),
            translate_x_pct: -50.0,
            translate_y_pct: 50.0,
        },
    }
}

/// Visual centroid category for an icon glyph inside a square bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum IconShapeKind {
    /// Visually symmetric glyph (square, circle, plus, search): zero offset.
    #[default]
    Symmetric,
    /// Right-pointing triangle (`▶`): centroid lies `1/3` from the left edge, so nudging right by
    /// `~8.3%` optically centers it inside circular or square buttons.
    PlayRight,
    /// Left-pointing triangle (`◀`): mirrors [`Self::PlayRight`].
    PlayLeft,
    /// Right-pointing chevron (`›`): subtle `+4%` nudge toward the open side.
    ChevronRight,
    /// Left-pointing chevron (`‹`): subtle `-4%` nudge toward the open side.
    ChevronLeft,
    /// Up-pointing arrow/triangle: subtle `-4%` Y nudge.
    ArrowUp,
    /// Down-pointing arrow/triangle: subtle `+4%` Y nudge.
    ArrowDown,
    /// Checkmark glyph: subtle `-2%` X, `+2%` Y balance.
    Checkmark,
    /// Explicit optical ratios (`x_ratio * size`, `y_ratio * size`).
    Custom {
        /// Horizontal shift as a fraction of icon size.
        x_ratio: f32,
        /// Vertical shift as a fraction of icon size.
        y_ratio: f32,
    },
}

/// Optical translation offset in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OpticalOffset {
    /// Horizontal offset in logical pixels.
    pub x: f32,
    /// Vertical offset in logical pixels.
    pub y: f32,
}

/// Computes the optical centering offset `(x, y)` in logical pixels for an icon of `icon_size_px`.
///
/// Mirrors horizontal offsets for directional shapes in RTL layouts. Strictly zero-allocation.
#[inline]
pub fn icon_optical_offset(shape: IconShapeKind, icon_size_px: f32, rtl: bool) -> OpticalOffset {
    if !icon_size_px.is_finite() || icon_size_px <= 0.0 {
        return OpticalOffset::default();
    }
    let (mut rx, ry, directional) = match shape {
        IconShapeKind::Symmetric => (0.0, 0.0, false),
        IconShapeKind::PlayRight => (1.0 / 12.0, 0.0, true),
        IconShapeKind::PlayLeft => (-1.0 / 12.0, 0.0, true),
        IconShapeKind::ChevronRight => (0.04, 0.0, true),
        IconShapeKind::ChevronLeft => (-0.04, 0.0, true),
        IconShapeKind::ArrowUp => (0.0, -0.04, false),
        IconShapeKind::ArrowDown => (0.0, 0.04, false),
        IconShapeKind::Checkmark => (-0.02, 0.02, false),
        IconShapeKind::Custom { x_ratio, y_ratio } => (
            if x_ratio.is_finite() { x_ratio } else { 0.0 },
            if y_ratio.is_finite() { y_ratio } else { 0.0 },
            false,
        ),
    };
    if directional && rtl {
        rx = -rx;
    }
    OpticalOffset {
        x: icon_size_px * rx,
        y: icon_size_px * ry,
    }
}

/// Computes optically balanced `(padding_inline_start, padding_inline_end)` for a button pairing
/// text with a leading and/or trailing icon.
#[inline]
pub fn icon_button_padding_asymmetry(
    base_padding_x: f32,
    has_leading_icon: bool,
    has_trailing_icon: bool,
) -> (f32, f32) {
    let base = if base_padding_x.is_finite() && base_padding_x > 0.0 {
        base_padding_x
    } else {
        0.0
    };
    let start = if has_leading_icon { base * 0.82 } else { base };
    let end = if has_trailing_icon { base * 0.82 } else { base };
    (start, end)
}

/// Intrinsic dimensions and optional visual density weight of a logo in a `LogoOpticalRow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogoDimensions {
    /// Intrinsic logo width (e.g. SVG viewBox width).
    pub width: f32,
    /// Intrinsic logo height (e.g. SVG viewBox height).
    pub height: f32,
    /// Optional per-logo visual weight adjustment (`1.0` = neutral, `< 1.0` for heavy filled blocks,
    /// `> 1.0` for ultra-thin wordmarks).
    pub optical_weight: f32,
}

impl LogoDimensions {
    /// Creates neutral-weight [`LogoDimensions`].
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            optical_weight: 1.0,
        }
    }

    /// Sets a custom optical weight multiplier (clamped to `[0.5, 1.5]` during solve).
    #[inline]
    pub const fn with_weight(mut self, optical_weight: f32) -> Self {
        self.optical_weight = optical_weight;
        self
    }
}

/// Equalization parameters for [`compute_logo_optical_size`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogoOpticalConfig {
    /// Reference height in logical pixels for a square (`1:1`) logo.
    pub base_height_px: f32,
    /// Aspect-ratio dampening exponent (`0.5` equalizes visual bounding area `W × H = const`).
    pub area_exponent: f32,
    /// Lower height clamp in logical pixels so ultra-wide wordmarks stay readable.
    pub min_height_px: f32,
    /// Upper height clamp in logical pixels so tall marks never overpower neighbors.
    pub max_height_px: f32,
}

impl Default for LogoOpticalConfig {
    #[inline]
    fn default() -> Self {
        Self {
            base_height_px: 28.0,
            area_exponent: 0.45,
            min_height_px: 14.0,
            max_height_px: 40.0,
        }
    }
}

/// Equalized output dimensions for one logo inside a row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedLogoBox {
    /// Resolved rendered width in logical pixels.
    pub width_px: f32,
    /// Resolved rendered height in logical pixels.
    pub height_px: f32,
    /// Scale factor applied relative to `dims.height`.
    pub scale: f32,
}

/// Equalizes visual optical height across inconsistently proportioned logos using the area
/// equalization law `h = base_height * (w / h)^(-exponent) * optical_weight`, clamped safely to
/// sanitized `[min_height_px, max_height_px]`.
///
/// Strictly zero-allocation and safe on zero, negative, `NaN`, or inverted (`min > max`) inputs.
#[inline]
pub fn compute_logo_optical_size(
    dims: LogoDimensions,
    config: LogoOpticalConfig,
) -> ResolvedLogoBox {
    let base_h = if config.base_height_px.is_finite() && config.base_height_px > 0.0 {
        config.base_height_px
    } else {
        28.0
    };
    let raw_min = if config.min_height_px.is_finite() && config.min_height_px > 0.0 {
        config.min_height_px
    } else {
        base_h * 0.5
    };
    let raw_max = if config.max_height_px.is_finite() && config.max_height_px > 0.0 {
        config.max_height_px
    } else {
        base_h * 1.5
    };
    let (min_h, max_h) = if raw_min <= raw_max {
        (raw_min, raw_max)
    } else {
        (raw_max, raw_min)
    };
    let exp = if config.area_exponent.is_finite() {
        config.area_exponent.clamp(0.0, 1.0)
    } else {
        0.45
    };
    let weight = if dims.optical_weight.is_finite() && dims.optical_weight > 0.0 {
        dims.optical_weight.clamp(0.5, 1.5)
    } else {
        1.0
    };

    if !dims.width.is_finite()
        || !dims.height.is_finite()
        || dims.width <= 0.0
        || dims.height <= 0.0
    {
        let fallback_h = base_h.clamp(min_h, max_h);
        return ResolvedLogoBox {
            width_px: fallback_h,
            height_px: fallback_h,
            scale: 1.0,
        };
    }

    let aspect = dims.width / dims.height;
    let raw_h = base_h * aspect.powf(-exp) * weight;
    let height_px = if raw_h.is_finite() {
        raw_h.clamp(min_h, max_h)
    } else {
        base_h.clamp(min_h, max_h)
    };
    let width_px = height_px * aspect;
    ResolvedLogoBox {
        width_px,
        height_px,
        scale: height_px / dims.height,
    }
}
