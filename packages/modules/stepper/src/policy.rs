//! Single-source cross-host default stepper geometry and light/dark colors (`STEPPER_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `[u64; 2]`
//! `[light, dark]` tables so every target language (`C`, `Swift`, `Java`, `Dart`, `TypeScript`)
//! receives every color word losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and light/dark RGBA colors for standalone `nv.stepper` controls.
    pub policy STEPPER_POLICY = "stepper" in PolicyHome::Module("stepper"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/stepper/cxx/include/nv/stepper/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/stepper/apple/Sources/NativeViewStepperApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/stepper/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/stepper/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/stepper/ts/",
        },
    ];
    /// Default stepper control width in logical px.
    pub const STEPPER_DEFAULT_WIDTH_PX: u16 = 94;
    /// Default stepper control height in logical px.
    pub const STEPPER_DEFAULT_HEIGHT_PX: u16 = 32;
    /// Minimum stepper control width in logical px (`AvailableSpace::MinContent` floor).
    pub const STEPPER_MIN_WIDTH_PX: u16 = 64;
    /// Default outer corner radius in logical px.
    pub const STEPPER_CORNER_RADIUS_PX: u16 = 8;
    /// Default border and divider stroke width in logical px.
    pub const STEPPER_BORDER_WIDTH_PX: u16 = 1;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const STEPPER_DISABLED_ALPHA_PCT: u16 = 50;
    /// Pill surface background RGBA words (`[light: #F1F5F9, dark: #1E293B]`).
    pub const STEPPER_SURFACE_RGBA: [u64; 2] = [0xFFF9_F5F1, 0xFF3B_291E];
    /// Outer border stroke RGBA words (`[light: #CBD5E1, dark: #475569]`).
    pub const STEPPER_BORDER_RGBA: [u64; 2] = [0xFFE1_D5CB, 0xFF69_5547];
    /// Center divider RGBA words (`[light: #CBD5E1, dark: #475569]`).
    pub const STEPPER_DIVIDER_RGBA: [u64; 2] = [0xFFE1_D5CB, 0xFF69_5547];
    /// Plus/minus glyph RGBA words (`[light: #0F172A, dark: #F8FAFC]`).
    pub const STEPPER_GLYPH_RGBA: [u64; 2] = [0xFF2A_170F, 0xFFFC_FAF8];
    /// Default accent tint RGBA words (`[light: #2563EB, dark: #3B82F6]`).
    pub const STEPPER_ACCENT_RGBA: [u64; 2] = [0xFFEB_6325, 0xFFF6_823B];
}

const _: () = {
    assert!(STEPPER_SURFACE_RGBA[0] == Rgba::rgb(0xF1, 0xF5, 0xF9).to_word() as u64);
    assert!(STEPPER_SURFACE_RGBA[1] == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(STEPPER_BORDER_RGBA[0] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(STEPPER_BORDER_RGBA[1] == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(STEPPER_DIVIDER_RGBA[0] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(STEPPER_DIVIDER_RGBA[1] == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(STEPPER_GLYPH_RGBA[0] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(STEPPER_GLYPH_RGBA[1] == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(STEPPER_ACCENT_RGBA[0] == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(STEPPER_ACCENT_RGBA[1] == Rgba::rgb(0x3B, 0x82, 0xF6).to_word() as u64);
};

/// Default stepper width in logical px (`94px`).
#[inline]
pub const fn stepper_default_width() -> f32 {
    STEPPER_DEFAULT_WIDTH_PX as f32
}

/// Default stepper height in logical px (`32px`).
#[inline]
pub const fn stepper_default_height() -> f32 {
    STEPPER_DEFAULT_HEIGHT_PX as f32
}

/// Minimum stepper width in logical px (`64px`).
#[inline]
pub const fn stepper_min_width() -> f32 {
    STEPPER_MIN_WIDTH_PX as f32
}

/// Default outer corner radius in logical px (`8px`).
#[inline]
pub const fn stepper_corner_radius() -> f32 {
    STEPPER_CORNER_RADIUS_PX as f32
}

/// Default border and divider stroke width in logical px (`1px`).
#[inline]
pub const fn stepper_border_width() -> f32 {
    STEPPER_BORDER_WIDTH_PX as f32
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn stepper_disabled_alpha() -> f32 {
    (STEPPER_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Default pill surface fill color for light (`dark == false`) or dark (`dark == true`) themes.
#[inline]
pub const fn stepper_surface_color(dark: bool) -> Rgba {
    Rgba(STEPPER_SURFACE_RGBA[dark as usize] as u32)
}

/// Default outer border color for light or dark themes.
#[inline]
pub const fn stepper_border_color(dark: bool) -> Rgba {
    Rgba(STEPPER_BORDER_RGBA[dark as usize] as u32)
}

/// Default center divider color for light or dark themes.
#[inline]
pub const fn stepper_divider_color(dark: bool) -> Rgba {
    Rgba(STEPPER_DIVIDER_RGBA[dark as usize] as u32)
}

/// Default plus/minus glyph color for light or dark themes.
#[inline]
pub const fn stepper_glyph_color(dark: bool) -> Rgba {
    Rgba(STEPPER_GLYPH_RGBA[dark as usize] as u32)
}

/// Default accent tint color for light or dark themes.
#[inline]
pub const fn stepper_accent_color(dark: bool) -> Rgba {
    Rgba(STEPPER_ACCENT_RGBA[dark as usize] as u32)
}
