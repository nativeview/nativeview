#[nve_hybrid_macros::nve_hybrid_spec(namespace = "system_env")]
pub mod ffi {
    /// Raw C-ABI color scheme discriminant matching `nve_abi::ColorScheme::opt_to_u8` (`None = 0`, `Light = 1`, `Dark = 2`).
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum RawColorScheme {
        Unspecified = 0,
        Light = 1,
        Dark = 2,
    }

    /// Raw C-ABI contrast preference matching `nve_abi::ContrastLevel` (`Standard = 0`, `High = 1`).
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum RawContrastLevel {
        Standard = 0,
        High = 1,
    }

    /// 12-byte C-ABI POD system theme & display accessibility snapshot.
    #[repr(C)]
    #[nve_hybrid_struct(size = 12)]
    pub struct RawThemeSnapshot {
        #[offset(0)]
        pub color_scheme: RawColorScheme,
        #[offset(1)]
        pub contrast: RawContrastLevel,
        #[offset(2)]
        pub reduced_motion: bool,
        #[offset(3)]
        pub reduced_transparency: bool,
        #[offset(4)]
        pub accent_rgba: u32,
        #[offset(8)]
        pub font_scale_x1000: u16,
        #[offset(10)]
        pub scale_factor_x100: u16,
    }

    /// Text writing direction for a locale.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum TextDirection {
        Ltr = 0,
        Rtl = 1,
    }

    /// System locale & regional formatting snapshot.
    #[nve_hybrid_struct(default = false)]
    pub struct LocaleSnapshot {
        pub tag: String,
        pub language: String,
        pub region: String,
        pub text_direction: TextDirection,
        pub uses_24h_clock: bool,
        pub timezone: String,
    }

    /// Live system theme & locale host capability (`interface_id = 0x0014`).
    #[nve_hybrid_module(
        name = "SystemEnv",
        binding = "direct",
        impl = "host",
        interface_id = 0x0014
    )]
    pub trait SystemEnvSpec {
        /// Returns the current 12-byte POD system theme snapshot.
        fn get_theme(&self) -> Result<RawThemeSnapshot, NveModStatus>;
        /// Returns the current system locale snapshot.
        fn get_locale(&self) -> Result<LocaleSnapshot, NveModStatus>;
        /// Retained snapshot event emitted when OS appearance, contrast, motion, or DPR changes.
        #[event(retained)]
        fn theme_changed(&self, snapshot: RawThemeSnapshot);
        /// Retained snapshot event emitted when OS language, region, or timezone changes.
        #[event(retained)]
        fn locale_changed(&self, locale: LocaleSnapshot);
    }
}
pub use ffi::*;
