//! Single-source hybrid C-ABI specification for `nativeview-system-env`.

/// Generated FFI contract, host ops table, and event codecs for `system_env`.
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "system_env")]
pub mod ffi {
    /// Raw C-ABI color scheme discriminant matching `nativeview_abi::ColorScheme::opt_to_u8` (`None = 0`, `Light = 1`, `Dark = 2`).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum RawColorScheme {
        /// No explicit light/dark preference reported by the OS.
        Unspecified = 0,
        /// Light appearance.
        Light = 1,
        /// Dark appearance.
        Dark = 2,
    }

    /// Raw C-ABI contrast preference matching `nativeview_abi::ContrastLevel` (`Standard = 0`, `High = 1`).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum RawContrastLevel {
        /// Standard OS contrast.
        Standard = 0,
        /// Increased / high contrast accessibility mode.
        High = 1,
    }

    /// 12-byte C-ABI POD system theme & display accessibility snapshot.
    #[repr(C)]
    #[nv_hybrid_struct(size = 12)]
    pub struct RawThemeSnapshot {
        /// Raw color scheme discriminant.
        #[offset(0)]
        pub color_scheme: RawColorScheme,
        /// Raw contrast preference.
        #[offset(1)]
        pub contrast: RawContrastLevel,
        /// Whether reduced motion is enabled.
        #[offset(2)]
        pub reduced_motion: bool,
        /// Whether reduced transparency is enabled.
        #[offset(3)]
        pub reduced_transparency: bool,
        /// Packed `0xRRGGBBAA` system accent color.
        #[offset(4)]
        pub accent_rgba: u32,
        /// Font scale multiplied by `1000`.
        #[offset(8)]
        pub font_scale_x1000: u16,
        /// Display scale factor multiplied by `100`.
        #[offset(10)]
        pub scale_factor_x100: u16,
    }

    /// Text writing direction for a locale.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum TextDirection {
        /// Left-to-right writing direction.
        Ltr = 0,
        /// Right-to-left writing direction.
        Rtl = 1,
    }

    /// System locale & regional formatting snapshot.
    #[nv_hybrid_struct(default = false)]
    pub struct LocaleSnapshot {
        /// Normalized BCP-47 locale tag (e.g. `"en-US"` or `"ar-EG"`).
        pub tag: String,
        /// Lowercase ISO-639 language subtag (e.g. `"en"`).
        pub language: String,
        /// Uppercase ISO-3166/UN-M.49 region subtag (empty if unspecified).
        pub region: String,
        /// Primary script writing direction ([`TextDirection::Ltr`] or [`TextDirection::Rtl`]).
        pub text_direction: TextDirection,
        /// Whether the user prefers a 24-hour clock format.
        pub uses_24h_clock: bool,
        /// IANA timezone identifier (e.g. `"UTC"` or `"America/New_York"`).
        pub timezone: String,
    }

    /// Live system theme & locale host capability (`interface_id = 0x0014`).
    #[nv_hybrid_module(
        name = "SystemEnv",
        binding = "direct",
        impl = "host",
        interface_id = 0x0014
    )]
    pub trait SystemEnvSpec {
        /// Returns the current 12-byte POD system theme snapshot.
        fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus>;
        /// Returns the current system locale snapshot.
        fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus>;
        /// Retained snapshot event emitted when OS appearance, contrast, motion, or DPR changes.
        #[event(retained)]
        fn theme_changed(&self, snapshot: RawThemeSnapshot);
        /// Retained snapshot event emitted when OS language, region, or timezone changes.
        #[event(retained)]
        fn locale_changed(&self, locale: LocaleSnapshot);
    }
}
pub use ffi::*;
