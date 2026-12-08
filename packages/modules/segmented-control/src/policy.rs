//! Single-source cross-host default segmented control geometry and light/dark colors
//! (`SEGMENTED_CONTROL_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `[u64; 2]`
//! `[light, dark]` tables so every target language (`C`, `Swift`, `Java`, `Dart`) receives every
//! color word losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and light/dark RGBA colors for standalone `nv.segmented_control` controls.
    pub policy SEGMENTED_CONTROL_POLICY = "segmented-control" in PolicyHome::Module("segmented-control"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/segmented-control/cxx/include/nv/segmented_control/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/segmented-control/apple/Sources/NativeViewSegmentedControlApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/segmented-control/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/segmented-control/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/segmented-control/ts/",
        },
    ];
    /// Default control height in logical px.
    pub const SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX: u16 = 32;
    /// Minimum width per segment in logical px.
    pub const SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX: u16 = 64;
    /// Horizontal padding inside each segment in logical px.
    pub const SEGMENTED_CONTROL_SEGMENT_PADDING_X_PX: u16 = 12;
    /// Outer track corner radius in logical px.
    pub const SEGMENTED_CONTROL_OUTER_RADIUS_PX: u16 = 8;
    /// Active selection pill corner radius in logical px.
    pub const SEGMENTED_CONTROL_PILL_RADIUS_PX: u16 = 6;
    /// Inner inset between outer track edge and active pill in logical px.
    pub const SEGMENTED_CONTROL_INNER_INSET_PX: u16 = 2;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const SEGMENTED_CONTROL_DISABLED_ALPHA_PCT: u16 = 50;
    /// Track background RGBA words (`[light: #E2E8F0, dark: #1E293B]`).
    pub const SEGMENTED_CONTROL_TRACK_RGBA: [u64; 2] = [0xFFF0_E8E2, 0xFF3B_291E];
    /// Active selection pill RGBA words (`[light: #FFFFFF, dark: #334155]`).
    pub const SEGMENTED_CONTROL_PILL_RGBA: [u64; 2] = [0xFFFF_FFFF, 0xFF55_4133];
    /// Track border and segment divider RGBA words (`[light: #CBD5E1, dark: #475569]`).
    pub const SEGMENTED_CONTROL_BORDER_RGBA: [u64; 2] = [0xFFE1_D5CB, 0xFF69_5547];
    /// Segment label text RGBA words (`[light: #0F172A, dark: #F8FAFC]`).
    pub const SEGMENTED_CONTROL_TEXT_RGBA: [u64; 2] = [0xFF2A_170F, 0xFFFC_FAF8];
    /// Default accent tint RGBA words (`[light: #2563EB, dark: #3B82F6]`).
    pub const SEGMENTED_CONTROL_ACCENT_RGBA: [u64; 2] = [0xFFEB_6325, 0xFFF6_823B];
}

const _: () = {
    assert!(SEGMENTED_CONTROL_TRACK_RGBA[0] == Rgba::rgb(0xE2, 0xE8, 0xF0).to_word() as u64);
    assert!(SEGMENTED_CONTROL_TRACK_RGBA[1] == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(SEGMENTED_CONTROL_PILL_RGBA[0] == Rgba::WHITE.to_word() as u64);
    assert!(SEGMENTED_CONTROL_PILL_RGBA[1] == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
    assert!(SEGMENTED_CONTROL_BORDER_RGBA[0] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(SEGMENTED_CONTROL_BORDER_RGBA[1] == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(SEGMENTED_CONTROL_TEXT_RGBA[0] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(SEGMENTED_CONTROL_TEXT_RGBA[1] == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(SEGMENTED_CONTROL_ACCENT_RGBA[0] == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(SEGMENTED_CONTROL_ACCENT_RGBA[1] == Rgba::rgb(0x3B, 0x82, 0xF6).to_word() as u64);
};

/// Default control height in logical px (`32px`).
#[inline]
pub const fn segmented_control_default_height() -> f32 {
    SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX as f32
}

/// Minimum segment width in logical px (`64px`).
#[inline]
pub const fn segmented_control_min_segment_width() -> f32 {
    SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX as f32
}

/// Default horizontal padding inside each segment in logical px (`12px`).
#[inline]
pub const fn segmented_control_segment_padding_x() -> f32 {
    SEGMENTED_CONTROL_SEGMENT_PADDING_X_PX as f32
}

/// Outer track corner radius in logical px (`8px`).
#[inline]
pub const fn segmented_control_outer_radius() -> f32 {
    SEGMENTED_CONTROL_OUTER_RADIUS_PX as f32
}

/// Active selection pill corner radius in logical px (`6px`).
#[inline]
pub const fn segmented_control_pill_radius() -> f32 {
    SEGMENTED_CONTROL_PILL_RADIUS_PX as f32
}

/// Inner inset between outer track edge and active pill in logical px (`2px`).
#[inline]
pub const fn segmented_control_inner_inset() -> f32 {
    SEGMENTED_CONTROL_INNER_INSET_PX as f32
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn segmented_control_disabled_alpha() -> f32 {
    (SEGMENTED_CONTROL_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Default track fill color for light (`dark == false`) or dark (`dark == true`) themes.
#[inline]
pub const fn segmented_control_track_color(dark: bool) -> Rgba {
    Rgba(SEGMENTED_CONTROL_TRACK_RGBA[dark as usize] as u32)
}

/// Default active pill fill color for light or dark themes.
#[inline]
pub const fn segmented_control_pill_color(dark: bool) -> Rgba {
    Rgba(SEGMENTED_CONTROL_PILL_RGBA[dark as usize] as u32)
}

/// Default track border and segment divider color for light or dark themes.
#[inline]
pub const fn segmented_control_border_color(dark: bool) -> Rgba {
    Rgba(SEGMENTED_CONTROL_BORDER_RGBA[dark as usize] as u32)
}

/// Default segment label text color for light or dark themes.
#[inline]
pub const fn segmented_control_text_color(dark: bool) -> Rgba {
    Rgba(SEGMENTED_CONTROL_TEXT_RGBA[dark as usize] as u32)
}

/// Default accent tint color for light or dark themes.
#[inline]
pub const fn segmented_control_accent_color(dark: bool) -> Rgba {
    Rgba(SEGMENTED_CONTROL_ACCENT_RGBA[dark as usize] as u32)
}
