//! Core Liquid Glass material vocabulary and optical defaults.
//!
//! Single source of truth for Liquid Glass parameters (`GlassVariant`, `GLASS_FLAG_*`,
//! `GlassOptics`) shared across `nativeview-glass`, `nativeview-ui`, and all platform leaves.

use nativeview_store::{Rgba, WordEnum};

/// Liquid Glass material style (`Regular`, `Clear`, `Tinted`, or `Container` merge group).
///
/// Maps directly to Apple OS 26+ `UIGlassEffectStyle` / `NSGlassEffectViewStyle` / SwiftUI `Glass`
/// and `UIGlassContainerEffect` / `NSGlassEffectContainerView` / `GlassEffectContainer`, and
/// resolves canonical optical profiles on shader-backed hosts (Skia SkSL, Android/Compose AGSL,
/// Flutter `FragmentProgram`, Web SVG displacement, Direct2D, GTK4, Qt 6, and TUI).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum GlassVariant {
    /// Standard Liquid Glass: balanced backdrop blur, vivid saturation, crisp lens refraction,
    /// and dual opposing specular rim highlights.
    #[default]
    Regular = 0,
    /// High-clarity Liquid Glass: lighter blur with stronger edge refraction for floating chrome
    /// over rich photography, video, or colorful canvas backdrops.
    Clear = 1,
    /// Adaptive tinted Liquid Glass: deeper frosted diffusion and stronger tint chroma for higher
    /// legibility over high-contrast or busy backdrops.
    Tinted = 2,
    /// Glass merging container (`UIGlassContainerEffect`, `NSGlassEffectContainerView`, SwiftUI
    /// `GlassEffectContainer`, and smooth-union shader group scope). Descendant glass shapes
    /// within `merge_spacing` smoothly merge into a continuous liquid silhouette.
    Container = 3,
}

nativeview_abi::impl_variant_cases!(GlassVariant => Regular, Clear, Tinted, Container);

/// Bitflag on `Glass::glass_flags`: enables interactive pointer/touch shimmer and lens response
/// (`UIGlassEffect.interactive`, `NSGlassEffectView.effectIsInteractive`, SwiftUI `.interactive()`).
pub const GLASS_FLAG_INTERACTIVE: u8 = 1 << 0;

/// Bitflag on `Glass::glass_flags`: forces G2 continuous superellipse curvature even when
/// `Visual::corner_curve` is `Circular`.
pub const GLASS_FLAG_CONTINUOUS_CORNERS: u8 = 1 << 1;

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` bitflags wrapper for `Glass::glass_flags`
    /// (`GLASS_FLAG_INTERACTIVE`, `GLASS_FLAG_CONTINUOUS_CORNERS`).
    pub struct GlassFlags(pub u8);
}

impl GlassFlags {
    /// Empty glass flags (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns `true` when every bit in `mask` is set.
    #[inline(always)]
    pub const fn contains(self, mask: u8) -> bool {
        (self.0 & mask) == mask
    }
}

/// Maximum number of nearby sibling glass shapes blended via smooth-union SDF in one shader pass.
pub const GLASS_MAX_MERGED_SIBLINGS: usize = 8;

/// Default proximity spacing (logical px) at which grouped glass shapes begin merging.
pub const GLASS_DEFAULT_MERGE_SPACING: f32 = 24.0;

/// Optical lens bevel thickness (logical px) factored from Apple OS 26/27 `SDFLayer` parameters.
pub const GLASS_LENS_BEVEL_HEIGHT: f32 = 18.0;

/// Optical lens edge curvature (`0..1`) factored from Apple OS 26/27 `CASDFGlassDisplacementEffect`.
pub const GLASS_LENS_CURVATURE: f32 = 0.78;

/// Key specular rim light angle in radians (`-π/4`, top-left).
pub const GLASS_KEY_LIGHT_ANGLE_RAD: f32 = -core::f32::consts::FRAC_PI_4;

/// Fill specular rim light angle in radians (`+3π/4`, bottom-right).
pub const GLASS_FILL_LIGHT_ANGLE_RAD: f32 = 3.0 * core::f32::consts::FRAC_PI_4;

/// Resolved, finite optical parameters for rendering one Liquid Glass element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassOptics {
    /// Gaussian blur standard deviation in logical px (`>= 0`).
    pub blur_sigma: f32,
    /// Backdrop saturation multiplier (`>= 1.0`).
    pub saturation: f32,
    /// Optical lens refraction strength (`0.0..=1.0`).
    pub refraction: f32,
    /// Maximum lens UV displacement in logical px (`refraction * 24.0`).
    pub displacement_px: f32,
    /// Chromatic RGB dispersion amount along the lens rim (`0.0..=1.0`).
    pub chromatic_aberration: f32,
    /// Specular rim highlight intensity (`0.0..=1.0`).
    pub specular: f32,
    /// Translucent glass body wash opacity (`0.0..=1.0`) before explicit `tint`.
    pub base_tint_alpha: f32,
    /// Subtle brightness lift (`>= 1.0`) applied to the refracted backdrop.
    pub brightness: f32,
}

/// Clamps an optional override into `[0.0, 1.0]`, falling back to `default` when negative or
/// non-finite.
#[inline]
pub const fn sanitize_glass_unit(value: f32, default: f32) -> f32 {
    if !value.is_finite() || value < 0.0 {
        default
    } else if value > 1.0 {
        1.0
    } else {
        value
    }
}

/// Sanitizes a glass merge spacing value in logical px (defaults to
/// [`GLASS_DEFAULT_MERGE_SPACING`] when negative or non-finite, clamped to `0.0..=128.0`).
#[inline]
pub const fn sanitize_merge_spacing(spacing: f32) -> f32 {
    if !spacing.is_finite() || spacing < 0.0 {
        GLASS_DEFAULT_MERGE_SPACING
    } else if spacing > 128.0 {
        128.0
    } else {
        spacing
    }
}

/// Resolves the effective corner radius for a glass surface of size `(width, height)`, honoring an
/// explicit non-negative `override_radius` or falling back to `visual_radius`, clamped to
/// `min(width, height) * 0.5`.
#[inline]
pub const fn resolve_glass_corner_radius(
    override_radius: f32,
    visual_radius: f32,
    width: f32,
    height: f32,
) -> f32 {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    let raw = if override_radius.is_finite() && override_radius >= 0.0 {
        override_radius
    } else if visual_radius.is_finite() && visual_radius > 0.0 {
        visual_radius
    } else {
        0.0
    };
    let half_min = if width < height { width * 0.5 } else { height * 0.5 };
    if raw <= 0.0 {
        0.0
    } else if raw > half_min {
        half_min
    } else {
        raw
    }
}

impl GlassVariant {
    /// Returns `true` when this variant represents a glass merging container rather than a glass
    /// element surface.
    #[inline]
    pub const fn is_container(self) -> bool {
        matches!(self, Self::Container)
    }

    /// Default Gaussian blur sigma in logical px for this variant.
    #[inline]
    pub const fn default_blur_sigma(self) -> f32 {
        match self {
            Self::Regular => 12.0,
            Self::Clear => 4.0,
            Self::Tinted => 16.0,
            Self::Container => 0.0,
        }
    }

    /// Default backdrop saturation multiplier for this variant.
    #[inline]
    pub const fn default_saturation(self) -> f32 {
        match self {
            Self::Regular => 1.45,
            Self::Clear => 1.25,
            Self::Tinted => 1.60,
            Self::Container => 1.0,
        }
    }

    /// Default lens refraction strength (`0.0..=1.0`) for this variant.
    #[inline]
    pub const fn default_refraction(self) -> f32 {
        match self {
            Self::Regular => 0.70,
            Self::Clear => 0.85,
            Self::Tinted => 0.55,
            Self::Container => 0.0,
        }
    }

    /// Default specular rim highlight intensity (`0.0..=1.0`) for this variant.
    #[inline]
    pub const fn default_specular(self) -> f32 {
        match self {
            Self::Regular => 0.85,
            Self::Clear => 0.90,
            Self::Tinted => 0.75,
            Self::Container => 0.0,
        }
    }

    /// Default translucent white sheen opacity (`0.0..=1.0`) before explicit `tint`.
    #[inline]
    pub const fn default_base_tint_alpha(self) -> f32 {
        match self {
            Self::Regular => 0.05,
            Self::Clear => 0.02,
            Self::Tinted => 0.10,
            Self::Container => 0.0,
        }
    }

    /// Resolves complete optical parameters for this variant with optional `refraction`,
    /// `specular`, and `interactive` overrides.
    #[inline]
    pub const fn resolve_optics(
        self,
        refraction_override: f32,
        specular_override: f32,
        interactive: bool,
    ) -> GlassOptics {
        if matches!(self, Self::Container) {
            return GlassOptics {
                blur_sigma: 0.0,
                saturation: 1.0,
                refraction: 0.0,
                displacement_px: 0.0,
                chromatic_aberration: 0.0,
                specular: 0.0,
                base_tint_alpha: 0.0,
                brightness: 1.0,
            };
        }
        let refraction = sanitize_glass_unit(refraction_override, self.default_refraction());
        let base_spec = sanitize_glass_unit(specular_override, self.default_specular());
        let specular = if interactive {
            let boosted = base_spec + 0.10;
            if boosted > 1.0 { 1.0 } else { boosted }
        } else {
            base_spec
        };
        let brightness = if interactive { 1.04 } else { 1.02 };
        GlassOptics {
            blur_sigma: self.default_blur_sigma(),
            saturation: self.default_saturation(),
            refraction,
            displacement_px: refraction * 24.0,
            chromatic_aberration: refraction * 0.14,
            specular,
            base_tint_alpha: self.default_base_tint_alpha(),
            brightness,
        }
    }

    /// Returns a default subtle body tint when `explicit_tint` is `None` and the variant is
    /// `Tinted`, else returns `explicit_tint`.
    #[inline]
    pub const fn effective_tint(self, explicit_tint: Option<Rgba>) -> Option<Rgba> {
        match explicit_tint {
            Some(c) if c.a() > 0 => Some(c),
            _ if matches!(self, Self::Tinted) => Some(Rgba::new(241, 245, 249, 64)),
            _ => None,
        }
    }
}
