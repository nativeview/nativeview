//! Live viewport & user-preference environment types evaluated natively by [`super::MediaQuery`].

pub use nativeview_abi::{ColorScheme, DeviceTier};

/// Viewport orientation predicate (`@media (orientation: portrait | landscape)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaOrientation {
    /// Viewport height >= width (`orientation: portrait`).
    Portrait = 1,
    /// Viewport width > height (`orientation: landscape`).
    Landscape = 2,
}

/// Contrast preference predicate (`@media (prefers-contrast: more | less | custom)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaContrast {
    /// Higher contrast requested (`prefers-contrast: more`).
    More = 1,
    /// Lower contrast requested (`prefers-contrast: less`).
    Less = 2,
    /// Custom contrast palette (`prefers-contrast: custom`).
    Custom = 3,
}

/// Live OS/user contrast preference stored in [`MediaEnv`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaContrastPref {
    /// Default contrast (`prefers-contrast: no-preference`).
    #[default]
    NoPreference = 0,
    /// Higher contrast (`prefers-contrast: more`).
    More = 1,
    /// Lower contrast (`prefers-contrast: less`).
    Less = 2,
    /// Custom contrast (`prefers-contrast: custom`).
    Custom = 3,
}

/// Primary pointer precision predicate.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaPointer {
    /// Accurate primary pointer such as a mouse or trackpad (`pointer: fine`).
    Fine = 1,
    /// Limited-accuracy primary pointer such as touch (`pointer: coarse`).
    Coarse = 2,
}

/// Live viewport & user-preference snapshot evaluated natively by [`super::MediaQuery::matches`]
/// and viewport/calc length evaluation.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaEnv {
    /// Active viewport width in logical CSS points (`100vw`).
    pub width_pt: f32,
    /// Active viewport height in logical CSS points (`100vh`).
    pub height_pt: f32,
    /// Dynamic viewport height in logical CSS pixels (`100dvh`; `0.0` falls back to `height_pt`).
    pub dvh_px: f32,
    /// Small viewport height in logical CSS pixels (`100svh`; `0.0` falls back to `height_pt`).
    pub svh_px: f32,
    /// Large viewport height in logical CSS pixels (`100lvh`; `0.0` falls back to `height_pt`).
    pub lvh_px: f32,
    /// Safe-area top inset in logical CSS pixels (`env(safe-area-inset-top)`).
    pub safe_top_px: f32,
    /// Safe-area right inset in logical CSS pixels (`env(safe-area-inset-right)`).
    pub safe_right_px: f32,
    /// Safe-area bottom inset in logical CSS pixels (`env(safe-area-inset-bottom)`).
    pub safe_bottom_px: f32,
    /// Safe-area left inset in logical CSS pixels (`env(safe-area-inset-left)`).
    pub safe_left_px: f32,
    /// Soft keyboard bottom inset in logical CSS pixels.
    pub kb_bottom_px: f32,
    /// `true` when the user/OS prefers dark mode (`prefers-color-scheme: dark`).
    pub dark_mode: bool,
    /// `true` when the user/OS requests reduced motion (`prefers-reduced-motion: reduce`).
    pub reduced_motion: bool,
    /// `true` when the primary pointer is coarse/touch (`pointer: coarse`).
    pub coarse_pointer: bool,
    /// Coarse client device/network capability tier (`Constrained`, `Standard`, or `High`).
    pub device_tier: DeviceTier,
    /// `true` when rendering for print/PDF output (`@media print`).
    pub is_print: bool,
    /// User/OS contrast preference (`prefers-contrast`).
    pub contrast: MediaContrastPref,
    /// `true` when OS forced-colors / Windows High Contrast mode is active (`forced-colors: active`).
    pub forced_colors: bool,
}

impl MediaEnv {
    /// Active viewport height in logical pixels (non-finite / negative clamped to `0.0`).
    #[inline]
    pub const fn viewport_height_px(&self) -> f32 {
        if self.height_pt.is_finite() && self.height_pt > 0.0 {
            self.height_pt
        } else {
            0.0
        }
    }

    /// Effective dynamic viewport height (`100dvh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_dvh_px(&self) -> f32 {
        if self.dvh_px.is_finite() && self.dvh_px > 0.0 {
            self.dvh_px
        } else {
            self.viewport_height_px()
        }
    }

    /// Effective small viewport height (`100svh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_svh_px(&self) -> f32 {
        if self.svh_px.is_finite() && self.svh_px > 0.0 {
            self.svh_px
        } else {
            self.viewport_height_px()
        }
    }

    /// Effective large viewport height (`100lvh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_lvh_px(&self) -> f32 {
        if self.lvh_px.is_finite() && self.lvh_px > 0.0 {
            self.lvh_px
        } else {
            self.viewport_height_px()
        }
    }
}

impl Default for MediaEnv {
    fn default() -> Self {
        Self {
            width_pt: 1280.0,
            height_pt: 800.0,
            dvh_px: 0.0,
            svh_px: 0.0,
            lvh_px: 0.0,
            safe_top_px: 0.0,
            safe_right_px: 0.0,
            safe_bottom_px: 0.0,
            safe_left_px: 0.0,
            kb_bottom_px: 0.0,
            dark_mode: false,
            reduced_motion: false,
            coarse_pointer: false,
            device_tier: DeviceTier::Standard,
            is_print: false,
            contrast: MediaContrastPref::NoPreference,
            forced_colors: false,
        }
    }
}
