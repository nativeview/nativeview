//! Single-source cross-host default color picker geometry and light/dark colors
//! (`COLOR_PICKER_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `[u64; 2]`
//! `[light, dark]` tables so every target language (`C`, `Swift`, `Java`, `Dart`) receives every
//! color word losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and light/dark RGBA colors for standalone `nv.color_picker` controls.
    pub policy COLOR_PICKER_POLICY = "color-picker" in PolicyHome::Module("color-picker"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/color-picker/cxx/include/nv/color_picker/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/color-picker/apple/Sources/NativeViewColorPickerApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/color-picker/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/color-picker/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/color-picker/ts/",
        },
    ];
    /// Default swatch control width in logical px.
    pub const COLOR_PICKER_DEFAULT_WIDTH_PX: u16 = 44;
    /// Default swatch control height in logical px.
    pub const COLOR_PICKER_DEFAULT_HEIGHT_PX: u16 = 32;
    /// Default swatch corner radius in logical px.
    pub const COLOR_PICKER_CORNER_RADIUS_PX: u16 = 6;
    /// Default swatch border stroke width in logical px.
    pub const COLOR_PICKER_BORDER_WIDTH_PX: u16 = 1;
    /// Default alpha checkerboard tile edge size in logical px.
    pub const COLOR_PICKER_CHECKER_SIZE_PX: u16 = 4;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const COLOR_PICKER_DISABLED_ALPHA_PCT: u16 = 50;
    /// Outer border stroke RGBA words (`[light: #94A3B8, dark: #64748B]`).
    pub const COLOR_PICKER_BORDER_RGBA: [u64; 2] = [0xFFB8_A394, 0xFF8B_7464];
    /// Control frame surface background RGBA words (`[light: #FFFFFF, dark: #1E293B]`).
    pub const COLOR_PICKER_SURFACE_RGBA: [u64; 2] = [0xFFFF_FFFF, 0xFF3B_291E];
    /// Optional hex label text RGBA words (`[light: #0F172A, dark: #F8FAFC]`).
    pub const COLOR_PICKER_TEXT_RGBA: [u64; 2] = [0xFF2A_170F, 0xFFFC_FAF8];
    /// Alpha checkerboard light square RGBA words (`[light: #FFFFFF, dark: #334155]`).
    pub const COLOR_PICKER_CHECKER_LIGHT_RGBA: [u64; 2] = [0xFFFF_FFFF, 0xFF55_4133];
    /// Alpha checkerboard dark square RGBA words (`[light: #CBD5E1, dark: #1E293B]`).
    pub const COLOR_PICKER_CHECKER_DARK_RGBA: [u64; 2] = [0xFFE1_D5CB, 0xFF3B_291E];
}

const _: () = {
    assert!(COLOR_PICKER_BORDER_RGBA[0] == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(COLOR_PICKER_BORDER_RGBA[1] == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(COLOR_PICKER_SURFACE_RGBA[0] == Rgba::WHITE.to_word() as u64);
    assert!(COLOR_PICKER_SURFACE_RGBA[1] == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(COLOR_PICKER_TEXT_RGBA[0] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(COLOR_PICKER_TEXT_RGBA[1] == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(COLOR_PICKER_CHECKER_LIGHT_RGBA[0] == Rgba::WHITE.to_word() as u64);
    assert!(COLOR_PICKER_CHECKER_LIGHT_RGBA[1] == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
    assert!(COLOR_PICKER_CHECKER_DARK_RGBA[0] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(COLOR_PICKER_CHECKER_DARK_RGBA[1] == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
};

/// Default swatch width in logical px (`44px`).
#[inline]
pub const fn color_picker_default_width() -> f32 {
    COLOR_PICKER_DEFAULT_WIDTH_PX as f32
}

/// Default swatch height in logical px (`32px`).
#[inline]
pub const fn color_picker_default_height() -> f32 {
    COLOR_PICKER_DEFAULT_HEIGHT_PX as f32
}

/// Default corner radius in logical px (`6px`).
#[inline]
pub const fn color_picker_corner_radius() -> f32 {
    COLOR_PICKER_CORNER_RADIUS_PX as f32
}

/// Default border stroke width in logical px (`1px`).
#[inline]
pub const fn color_picker_border_width() -> f32 {
    COLOR_PICKER_BORDER_WIDTH_PX as f32
}

/// Default alpha checkerboard tile size in logical px (`4px`).
#[inline]
pub const fn color_picker_checker_size() -> f32 {
    COLOR_PICKER_CHECKER_SIZE_PX as f32
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn color_picker_disabled_alpha() -> f32 {
    (COLOR_PICKER_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Default outer border color for light (`dark == false`) or dark (`dark == true`) themes.
#[inline]
pub const fn color_picker_border_color(dark: bool) -> Rgba {
    Rgba(COLOR_PICKER_BORDER_RGBA[dark as usize] as u32)
}

/// Default control surface color for light or dark themes.
#[inline]
pub const fn color_picker_surface_color(dark: bool) -> Rgba {
    Rgba(COLOR_PICKER_SURFACE_RGBA[dark as usize] as u32)
}

/// Default hex label text color for light or dark themes.
#[inline]
pub const fn color_picker_text_color(dark: bool) -> Rgba {
    Rgba(COLOR_PICKER_TEXT_RGBA[dark as usize] as u32)
}

/// Default checkerboard light square color for light or dark themes.
#[inline]
pub const fn color_picker_checker_light_color(dark: bool) -> Rgba {
    Rgba(COLOR_PICKER_CHECKER_LIGHT_RGBA[dark as usize] as u32)
}

/// Default checkerboard dark square color for light or dark themes.
#[inline]
pub const fn color_picker_checker_dark_color(dark: bool) -> Rgba {
    Rgba(COLOR_PICKER_CHECKER_DARK_RGBA[dark as usize] as u32)
}
