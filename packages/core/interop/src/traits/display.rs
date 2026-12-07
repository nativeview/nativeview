//! Display color gamut, HDR/EDR headroom, and VRR refresh-rate environment traits
//! ([`DisplayColorGamut`], [`DisplayHdrHeadroom`], [`DisplayRefreshRate`],
//! [`DisplayCapabilities`]) implementing [`TraitKey`] so hosts can push live panel changes
//! (Display P3, XDR headroom shifts, ProMotion 120 Hz / external 60 Hz monitor drag) into
//! `ReactiveTraitStore` and views can subscribe reactively or override via `TraitScope`.

use nativeview_tables::ColorSpace;

use super::TraitKey;

/// Display panel color gamut capability reported by the OS/browser host.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DisplayColorGamut {
    /// Standard IEC 61966-2-1 sRGB gamut.
    #[default]
    Srgb = 0,
    /// Apple / W3C Display P3 wide color gamut.
    DisplayP3 = 1,
    /// ITU-R BT.2020 ultra-wide gamut.
    Rec2020 = 2,
}

impl DisplayColorGamut {
    /// Returns `true` when the display supports colors wider than sRGB (`DisplayP3` or `Rec2020`).
    #[inline]
    pub const fn supports_wide_color(self) -> bool {
        !matches!(self, Self::Srgb)
    }

    /// Maps this gamut to its matching [`ColorSpace`].
    #[inline]
    pub const fn to_color_space(self) -> ColorSpace {
        match self {
            Self::Srgb => ColorSpace::Srgb,
            Self::DisplayP3 => ColorSpace::DisplayP3,
            Self::Rec2020 => ColorSpace::Rec2020,
        }
    }
}

impl TraitKey for DisplayColorGamut {
    type Value = DisplayColorGamut;

    #[inline]
    fn default_value() -> Self::Value {
        DisplayColorGamut::Srgb
    }
}

/// Sanitizes an EDR / HDR headroom multiplier (`1.0` = SDR white, clamped to `[1.0, 16.0]`).
#[inline]
pub fn sanitize_hdr_headroom(headroom: f32) -> f32 {
    if headroom.is_finite() {
        headroom.clamp(1.0, 16.0)
    } else {
        1.0
    }
}

/// Sanitizes a display refresh rate in Hz (clamped to `[1.0, 480.0]`, fallback `60.0`).
#[inline]
pub fn sanitize_refresh_rate_hz(hz: f32) -> f32 {
    if hz.is_finite() && hz > 0.0 {
        hz.clamp(1.0, 480.0)
    } else {
        60.0
    }
}

/// Computes the frame budget in microseconds for `hz` Hz.
#[inline]
pub fn display_frame_budget_us(hz: f32) -> u64 {
    let clean = sanitize_refresh_rate_hz(hz);
    (1_000_000.0_f64 / f64::from(clean)).round() as u64
}

/// Marker [`TraitKey`] for live EDR / HDR luminance headroom (`f32`, `1.0` = SDR, `> 1.0` = HDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DisplayHdrHeadroom;

impl TraitKey for DisplayHdrHeadroom {
    type Value = f32;

    #[inline]
    fn default_value() -> Self::Value {
        1.0
    }
}

/// Marker [`TraitKey`] for live display peak refresh rate in Hz (`f32`, default `60.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DisplayRefreshRate;

impl TraitKey for DisplayRefreshRate {
    type Value = f32;

    #[inline]
    fn default_value() -> Self::Value {
        60.0
    }
}

/// Aggregate snapshot of the active display's wide-gamut, HDR headroom, and VRR capabilities.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayCapabilities {
    /// Active color gamut (`Srgb`, `DisplayP3`, or `Rec2020`).
    pub gamut: DisplayColorGamut,
    /// Current EDR / HDR luminance headroom (`1.0` = SDR, e.g. `2.0..=16.0` on XDR/HDR displays).
    pub hdr_headroom: f32,
    /// Maximum panel refresh rate in Hz (e.g. `60.0`, `120.0`, `240.0`).
    pub max_refresh_hz: f32,
    /// Whether the panel supports variable refresh rate (ProMotion / LTPO / Adaptive Sync).
    pub supports_vrr: bool,
}

impl Default for DisplayCapabilities {
    #[inline]
    fn default() -> Self {
        Self::SRGB_60HZ
    }
}

impl DisplayCapabilities {
    /// Standard 60 Hz SDR sRGB display baseline.
    pub const SRGB_60HZ: Self = Self {
        gamut: DisplayColorGamut::Srgb,
        hdr_headroom: 1.0,
        max_refresh_hz: 60.0,
        supports_vrr: false,
    };

    /// Apple ProMotion / XDR wide-gamut HDR 120 Hz preset (`DisplayP3`, `2.0×` headroom, `120 Hz` VRR).
    pub const PROMOTION_XDR: Self = Self {
        gamut: DisplayColorGamut::DisplayP3,
        hdr_headroom: 2.0,
        max_refresh_hz: 120.0,
        supports_vrr: true,
    };

    /// Returns a sanitized copy with finite clamped `hdr_headroom` and `max_refresh_hz`.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            gamut: self.gamut,
            hdr_headroom: sanitize_hdr_headroom(self.hdr_headroom),
            max_refresh_hz: sanitize_refresh_rate_hz(self.max_refresh_hz),
            supports_vrr: self.supports_vrr,
        }
    }

    /// Returns `true` when HDR headroom strictly exceeds SDR (`> 1.01`).
    #[inline]
    pub fn is_hdr(self) -> bool {
        sanitize_hdr_headroom(self.hdr_headroom) > 1.01
    }

    /// Returns `true` when the panel supports Display P3 or Rec.2020 wide gamut.
    #[inline]
    pub const fn supports_wide_color(self) -> bool {
        self.gamut.supports_wide_color()
    }

    /// Returns `true` when the panel supports `>= 90 Hz` high refresh.
    #[inline]
    pub fn supports_high_refresh(self) -> bool {
        sanitize_refresh_rate_hz(self.max_refresh_hz) >= 90.0
    }
}

impl TraitKey for DisplayCapabilities {
    type Value = DisplayCapabilities;

    #[inline]
    fn default_value() -> Self::Value {
        DisplayCapabilities::SRGB_60HZ
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{TraitOverrides, TraitStore};

    #[test]
    fn display_capability_traits_resolve_override_and_sanitize() {
        let store = TraitStore::default();
        assert_eq!(store.get::<DisplayColorGamut>(), DisplayColorGamut::Srgb);
        assert_eq!(store.get::<DisplayHdrHeadroom>(), 1.0);
        assert_eq!(store.get::<DisplayRefreshRate>(), 60.0);
        assert_eq!(store.get::<DisplayCapabilities>(), DisplayCapabilities::SRGB_60HZ);

        let overrides = TraitOverrides::new()
            .with::<DisplayColorGamut>(DisplayColorGamut::DisplayP3)
            .with::<DisplayHdrHeadroom>(2.5)
            .with::<DisplayRefreshRate>(120.0)
            .with::<DisplayCapabilities>(DisplayCapabilities::PROMOTION_XDR);
        let env = store.environment().with_overrides(&overrides);
        assert!(env.get::<DisplayColorGamut>().supports_wide_color());
        assert_eq!(env.get::<DisplayColorGamut>().to_color_space(), ColorSpace::DisplayP3);
        assert_eq!(env.get::<DisplayHdrHeadroom>(), 2.5);
        assert_eq!(env.get::<DisplayRefreshRate>(), 120.0);
        assert!(env.get::<DisplayCapabilities>().is_hdr());
        assert!(env.get::<DisplayCapabilities>().supports_high_refresh());

        assert_eq!(sanitize_hdr_headroom(f32::NAN), 1.0);
        assert_eq!(sanitize_hdr_headroom(0.2), 1.0);
        assert_eq!(sanitize_hdr_headroom(32.0), 16.0);
        assert_eq!(sanitize_refresh_rate_hz(-10.0), 60.0);
        assert_eq!(display_frame_budget_us(120.0), 8_333);
    }
}
