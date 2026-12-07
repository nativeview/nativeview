//! Display color gamut, HDR/EDR headroom, and VRR refresh-rate environment traits
//! ([`DisplayColorGamut`], [`DisplayHdrHeadroom`], [`DisplayRefreshRate`],
//! [`DisplayCapabilities`]) implementing [`TraitKey`] so hosts can push live panel changes
//! (Display P3, XDR headroom shifts, ProMotion 120 Hz / external 60 Hz monitor drag) into
//! `ReactiveTraitStore` and views can subscribe reactively or override via `TraitScope`.

use std::any::TypeId;

use nativeview_tables::ColorSpace;

use super::types::f32_changed;
use super::{TraitKey, TraitOverrides, TraitStore};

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

    #[inline]
    fn values_eq(a: &Self::Value, b: &Self::Value) -> bool {
        !f32_changed(*a, *b)
    }

    #[inline]
    fn sanitize_value(value: Self::Value) -> Self::Value {
        sanitize_hdr_headroom(value)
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

    #[inline]
    fn values_eq(a: &Self::Value, b: &Self::Value) -> bool {
        !f32_changed(*a, *b)
    }

    #[inline]
    fn sanitize_value(value: Self::Value) -> Self::Value {
        sanitize_refresh_rate_hz(value)
    }
}

/// Aggregate snapshot of the active display's wide-gamut, HDR headroom, and VRR capabilities.
#[derive(Debug, Clone, Copy)]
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

impl PartialEq for DisplayCapabilities {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.gamut == other.gamut
            && !f32_changed(self.hdr_headroom, other.hdr_headroom)
            && !f32_changed(self.max_refresh_hz, other.max_refresh_hz)
            && self.supports_vrr == other.supports_vrr
    }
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

    /// Publishes this sanitized snapshot alongside its granular keys ([`DisplayColorGamut`],
    /// [`DisplayHdrHeadroom`], [`DisplayRefreshRate`]) atomically into `overrides` so subscribers
    /// never observe split-brain drift between the aggregate and individual keys.
    #[inline]
    pub fn apply_to_overrides(&self, overrides: &mut TraitOverrides) {
        let clean = self.sanitized();
        overrides.set::<DisplayCapabilities>(clean);
        overrides.set::<DisplayColorGamut>(clean.gamut);
        overrides.set::<DisplayHdrHeadroom>(clean.hdr_headroom);
        overrides.set::<DisplayRefreshRate>(clean.max_refresh_hz);
    }

    /// Publishes this sanitized snapshot and all granular display keys into `store` in one atomic
    /// override batch, bumping `global_revision` at most once.
    #[inline]
    pub fn apply_to_store(&self, store: &mut TraitStore) -> (u32, Vec<TypeId>) {
        let mut overrides = TraitOverrides::new();
        self.apply_to_overrides(&mut overrides);
        store.apply_overrides(&overrides)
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

    #[test]
    fn display_traits_are_nan_idempotent_atomic_and_cover_boundaries() {
        // 1. NaN & -0.0 idempotency in TraitStore::set (prevents infinite reactive loops).
        let mut store = TraitStore::default();
        let nan_caps = DisplayCapabilities {
            gamut: DisplayColorGamut::Rec2020,
            hdr_headroom: f32::NAN,
            max_refresh_hz: f32::NAN,
            supports_vrr: true,
        };
        assert_eq!(nan_caps, nan_caps);
        assert!(store.set::<DisplayCapabilities>(nan_caps));
        assert!(!store.set::<DisplayCapabilities>(nan_caps), "repeated NaN caps must be idempotent");

        assert!(store.set::<DisplayHdrHeadroom>(f32::NAN));
        assert_eq!(store.get::<DisplayHdrHeadroom>(), 1.0);
        assert!(!store.set::<DisplayHdrHeadroom>(f32::NAN), "repeated NaN headroom must be idempotent");

        assert!(store.set::<DisplayRefreshRate>(f32::NAN));
        assert_eq!(store.get::<DisplayRefreshRate>(), 60.0);
        assert!(!store.set::<DisplayRefreshRate>(f32::NAN), "repeated NaN refresh must be idempotent");

        let neg_zero = DisplayCapabilities {
            gamut: DisplayColorGamut::Srgb,
            hdr_headroom: -0.0,
            max_refresh_hz: -0.0,
            supports_vrr: false,
        };
        let pos_zero = DisplayCapabilities {
            gamut: DisplayColorGamut::Srgb,
            hdr_headroom: 0.0,
            max_refresh_hz: 0.0,
            supports_vrr: false,
        };
        assert_eq!(neg_zero, pos_zero);

        // 2. Rec2020 gamut, sanitized(), is_hdr boundary, supports_high_refresh boundary.
        assert!(DisplayColorGamut::Rec2020.supports_wide_color());
        assert_eq!(DisplayColorGamut::Rec2020.to_color_space(), ColorSpace::Rec2020);
        assert!(!DisplayColorGamut::Srgb.supports_wide_color());
        assert_eq!(DisplayColorGamut::Srgb.to_color_space(), ColorSpace::Srgb);

        let clean = nan_caps.sanitized();
        assert_eq!(clean.hdr_headroom, 1.0);
        assert_eq!(clean.max_refresh_hz, 60.0);
        assert!(clean.supports_wide_color());

        assert!(!DisplayCapabilities { hdr_headroom: 1.0, ..DisplayCapabilities::SRGB_60HZ }.is_hdr());
        assert!(!DisplayCapabilities { hdr_headroom: 1.01, ..DisplayCapabilities::SRGB_60HZ }.is_hdr());
        assert!(DisplayCapabilities { hdr_headroom: 1.02, ..DisplayCapabilities::SRGB_60HZ }.is_hdr());
        assert!(!DisplayCapabilities { hdr_headroom: f32::NAN, ..DisplayCapabilities::SRGB_60HZ }.is_hdr());

        assert!(!DisplayCapabilities { max_refresh_hz: 89.9, ..DisplayCapabilities::SRGB_60HZ }.supports_high_refresh());
        assert!(DisplayCapabilities { max_refresh_hz: 90.0, ..DisplayCapabilities::SRGB_60HZ }.supports_high_refresh());
        assert!(!DisplayCapabilities { max_refresh_hz: f32::NAN, ..DisplayCapabilities::SRGB_60HZ }.supports_high_refresh());

        // 3. Atomic apply_to_overrides & apply_to_store keep all 4 keys synchronized with 1 revision bump.
        let mut atomic_store = TraitStore::default();
        let xdr = DisplayCapabilities {
            gamut: DisplayColorGamut::Rec2020,
            hdr_headroom: 4.0,
            max_refresh_hz: 240.0,
            supports_vrr: true,
        };
        let (_, changed) = xdr.apply_to_store(&mut atomic_store);
        assert_eq!(changed.len(), 4);
        assert_eq!(atomic_store.global_revision(), 1);
        assert_eq!(atomic_store.get::<DisplayCapabilities>(), xdr);
        assert_eq!(atomic_store.get::<DisplayColorGamut>(), DisplayColorGamut::Rec2020);
        assert_eq!(atomic_store.get::<DisplayHdrHeadroom>(), 4.0);
        assert_eq!(atomic_store.get::<DisplayRefreshRate>(), 240.0);

        let (_, changed_again) = xdr.apply_to_store(&mut atomic_store);
        assert!(changed_again.is_empty());
        assert_eq!(atomic_store.global_revision(), 1);
    }
}
