//! Platform-native backdrop blur material presets (`BlurMaterial`) folded directly onto
//! `Visual::backdrop_filter` (`FilterList` + native material hint byte in `FilterListRes`).
//!
//! Each tier lowers to a CSS-compatible `[Filter::Blur(sigma), Filter::Saturate(sat)]` filter list
//! while preserving a native material hint (`NV_BLUR_MATERIAL_*`) in the `FilterListRes` header so
//! Apple / Windows / OS hosts can opt into native vibrancy or material styling without maintaining
//! a separate backdrop blur table.

use nativeview_abi::{
    NV_BLUR_MATERIAL_CHROME, NV_BLUR_MATERIAL_MAX, NV_BLUR_MATERIAL_NONE, NV_BLUR_MATERIAL_REGULAR,
    NV_BLUR_MATERIAL_SYSTEM_MATERIAL, NV_BLUR_MATERIAL_THICK, NV_BLUR_MATERIAL_THIN,
    NV_BLUR_MATERIAL_ULTRA_THIN,
};
use nativeview_store::{Rgba, WordEnum};
use nativeview_tables::filter::{Filter, FilterList};

/// Platform-native backdrop blur material preset (`UltraThin`, `Thin`, `Regular`, `Thick`,
/// `Chrome`, `SystemMaterial`).
///
/// Lowers directly to a `Visual::backdrop_filter` [`FilterList`] (`blur` + `saturate`) paired with
/// a native material hint in the `FilterListRes` header (`NV_BLUR_MATERIAL_*`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BlurMaterial {
    /// Lightest frosted material (`blur(6px) saturate(1.25)`).
    #[default]
    UltraThin = 0,
    /// Subtle translucent material (`blur(10px) saturate(1.35)`).
    Thin = 1,
    /// Standard frosted material (`blur(16px) saturate(1.45)`).
    Regular = 2,
    /// Heavy frosted material (`blur(24px) saturate(1.55)`).
    Thick = 3,
    /// Navigation bar / chrome material (`blur(20px) saturate(1.5)`).
    Chrome = 4,
    /// OS system adaptive material (`blur(18px) saturate(1.45)`).
    SystemMaterial = 5,
}

/// Clamps blur material `intensity` into `[0.0, 1.0]`, defaulting non-finite values to `1.0`.
#[inline]
pub const fn sanitize_blur_intensity(intensity: f32) -> f32 {
    if !intensity.is_finite() {
        1.0
    } else if intensity < 0.0 {
        0.0
    } else if intensity > 1.0 {
        1.0
    } else {
        intensity
    }
}

impl BlurMaterial {
    /// Base Gaussian blur standard deviation in logical px at `intensity = 1.0`.
    #[inline]
    pub const fn css_blur_px(self) -> f32 {
        match self {
            Self::UltraThin => 6.0,
            Self::Thin => 10.0,
            Self::Regular => 16.0,
            Self::Thick => 24.0,
            Self::Chrome => 20.0,
            Self::SystemMaterial => 18.0,
        }
    }

    /// Base backdrop saturation boost at `intensity = 1.0`.
    #[inline]
    pub const fn saturation_boost(self) -> f32 {
        match self {
            Self::UltraThin => 1.25,
            Self::Thin => 1.35,
            Self::Regular => 1.45,
            Self::Thick => 1.55,
            Self::Chrome => 1.50,
            Self::SystemMaterial => 1.45,
        }
    }

    /// Resolves the effective logical blur standard deviation in px for `intensity` (`0.0..=1.0`).
    #[inline]
    pub const fn blur_radius_px(self, intensity: f32) -> f32 {
        let clamped = sanitize_blur_intensity(intensity);
        let px = self.css_blur_px() * clamped;
        if px > 0.0 { px } else { 0.0 }
    }

    /// Resolves the effective saturation factor for `intensity` (`1.0` at `intensity = 0.0`).
    #[inline]
    pub const fn saturation(self, intensity: f32) -> f32 {
        let clamped = sanitize_blur_intensity(intensity);
        1.0 + (self.saturation_boost() - 1.0) * clamped
    }

    /// Suggested frosted light-surface tint alpha (`0..=255`) scaled by `intensity`.
    #[inline]
    pub fn default_tint(self, intensity: f32) -> Rgba {
        let clamped = sanitize_blur_intensity(intensity);
        let base_alpha: f32 = match self {
            Self::UltraThin => 44.0,
            Self::Thin => 64.0,
            Self::Regular | Self::SystemMaterial => 88.0,
            Self::Chrome => 104.0,
            Self::Thick => 122.0,
        };
        let a = (base_alpha * clamped).round().clamp(0.0, 255.0) as u8;
        Rgba::new(241, 245, 249, a)
    }

    /// Lowers this material tier into a `Visual::backdrop_filter` [`FilterList`] (`blur` +
    /// `saturate`) tagged with this native material hint byte.
    #[inline]
    #[must_use]
    pub fn backdrop_filter(self, intensity: f32) -> FilterList {
        let blur = self.blur_radius_px(intensity);
        let sat = self.saturation(intensity);
        FilterList::from_slice(&[Filter::Blur(blur), Filter::Saturate(sat)])
            .with_material_hint(Self::to_hint_word(Some(self)) as u8)
    }

    /// Wire header word (`NV_BLUR_MATERIAL_*`, `0..=6`) for `FilterListRes`.
    #[inline]
    pub const fn to_hint_word(hint: Option<Self>) -> u32 {
        match hint {
            None => NV_BLUR_MATERIAL_NONE,
            Some(Self::UltraThin) => NV_BLUR_MATERIAL_ULTRA_THIN,
            Some(Self::Thin) => NV_BLUR_MATERIAL_THIN,
            Some(Self::Regular) => NV_BLUR_MATERIAL_REGULAR,
            Some(Self::Thick) => NV_BLUR_MATERIAL_THICK,
            Some(Self::Chrome) => NV_BLUR_MATERIAL_CHROME,
            Some(Self::SystemMaterial) => NV_BLUR_MATERIAL_SYSTEM_MATERIAL,
        }
    }
}

/// Error returned by [`BlurMaterial::from_hint_word`] for out-of-range raw hint words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidBlurMaterialHint(pub u32);

impl core::fmt::Display for InvalidBlurMaterialHint {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "invalid blur material hint word {} (expected 0..={NV_BLUR_MATERIAL_MAX})",
            self.0
        )
    }
}

impl std::error::Error for InvalidBlurMaterialHint {}

impl BlurMaterial {
    /// Decodes a validated `NV_BLUR_MATERIAL_*` header word (`0` -> `None`, `1..=6` -> `Some`).
    /// Returns [`InvalidBlurMaterialHint`] for out-of-range values (`> NV_BLUR_MATERIAL_MAX`).
    #[inline]
    pub const fn from_hint_word(word: u32) -> Result<Option<Self>, InvalidBlurMaterialHint> {
        if word == NV_BLUR_MATERIAL_NONE {
            return Ok(None);
        }
        match Self::try_from_word(word - 1) {
            Some(mat) => Ok(Some(mat)),
            None => Err(InvalidBlurMaterialHint(word)),
        }
    }

    /// Decodes a raw `u8` material hint from [`FilterList::material_hint`] or
    /// [`nativeview_tables::filter::FilterListView::material_hint`].
    #[inline]
    pub const fn from_hint(hint: u8) -> Option<Self> {
        if hint == 0 {
            None
        } else {
            Self::try_from_word((hint - 1) as u32)
        }
    }

    /// Returns `true` when `word` is a valid `NV_BLUR_MATERIAL_*` header value.
    #[inline]
    pub const fn is_valid_hint_word(word: u32) -> bool {
        word <= NV_BLUR_MATERIAL_MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::FlatResource;
    use nativeview_tables::filter::FilterListRes;

    #[test]
    fn blur_material_roundtrips_through_filter_list_resource() {
        let mat_list = BlurMaterial::Thick.backdrop_filter(0.5);
        assert_eq!(BlurMaterial::from_hint(mat_list.material_hint()), Some(BlurMaterial::Thick));
        let mut words = Vec::new();
        assert!(FilterListRes(mat_list).write_words(&mut words));
        let view = nativeview_tables::filter::FilterListView::new(&words).expect("valid resource");
        assert_eq!(BlurMaterial::from_hint(view.material_hint()), Some(BlurMaterial::Thick));
        assert_eq!(view.functions().material_hint(), mat_list.material_hint());
    }
}
