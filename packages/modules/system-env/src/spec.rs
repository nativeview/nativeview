//! Interface definition for `nativeview-system-env`: system theme and locale.

/// Types and host calls for reading the system theme and locale.
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "system_env")]
pub mod ffi {
    /// Light/dark appearance as a number: `0` unspecified, `1` light, `2` dark.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum RawColorScheme {
        /// The OS reports no light/dark preference.
        Unspecified = 0,
        /// Light appearance.
        Light = 1,
        /// Dark appearance.
        Dark = 2,
    }

    /// Contrast preference as a number: `0` standard, `1` high.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum RawContrastLevel {
        /// Standard OS contrast.
        Standard = 0,
        /// Increased / high contrast accessibility mode.
        High = 1,
    }

    /// Snapshot of the system theme and display accessibility settings.
    #[repr(C)]
    #[nv_hybrid_struct(size = 12)]
    pub struct RawThemeSnapshot {
        /// Light or dark appearance, e.g. `RawColorScheme::Dark`.
        #[offset(0)]
        pub color_scheme: RawColorScheme,
        /// Contrast preference, e.g. `RawContrastLevel::High`.
        #[offset(1)]
        pub contrast: RawContrastLevel,
        /// `true` if the user asked the OS to reduce animation, e.g. `true`.
        #[offset(2)]
        pub reduced_motion: bool,
        /// `true` if the user asked the OS to reduce transparency, e.g. `false`.
        #[offset(3)]
        pub reduced_transparency: bool,
        /// System accent color packed as `0xRRGGBBAA`, e.g. `0x007AFFFF` (opaque blue).
        #[offset(4)]
        pub accent_rgba: u32,
        /// User font scale multiplied by `1000`, e.g. `1250` for 1.25x text. `0` means not
        /// reported; `ThemeSnapshot::font_scale` reads it as `1.0`.
        #[offset(8)]
        pub font_scale_x1000: u16,
        /// Display scale factor multiplied by `100`, e.g. `200` for a 2x display. `0` means not
        /// reported and is not replaced by a default.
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

    /// Read the system theme and locale, and get notified when they change.
    #[nv_hybrid_module(
        name = "SystemEnv",
        binding = "direct",
        impl = "host",
        interface_id = 0x0014
    )]
    pub trait SystemEnvSpec {
        /// Reads the current system theme. Returns the snapshot, or an error status if the host
        /// cannot provide it.
        fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus>;
        /// Reads the current system locale. Returns the snapshot, or an error status if the host
        /// cannot provide it.
        fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus>;
        /// Event sent when the OS appearance, contrast, motion, transparency, accent color, font
        /// scale or display scale changes. Carries the new snapshot; the latest one is kept for
        /// new subscribers.
        #[event(retained)]
        fn theme_changed(&self, snapshot: RawThemeSnapshot);
        /// Event sent when the OS language, region, timezone, or 12/24-hour clock preference
        /// changes. Carries the new snapshot; the latest one is kept for new subscribers.
        #[event(retained)]
        fn locale_changed(&self, locale: LocaleSnapshot);
    }
}
pub use ffi::*;
