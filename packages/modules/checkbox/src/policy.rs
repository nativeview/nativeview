//! Single-source cross-host default checkbox geometry and colors (`CHECKBOX_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default box geometry and RGBA colors for standalone `nv.checkbox` controls.
    pub policy CHECKBOX_POLICY = "checkbox" in PolicyHome::Module("checkbox"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/checkbox/cxx/include/nv/checkbox/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/checkbox/apple/Sources/NativeViewCheckboxApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/checkbox/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/checkbox/dart/lib/",
        },
    ];
    /// Default checkbox square box width and height in logical px.
    pub const CHECKBOX_BOX_SIZE_PX: u16 = 20;
    /// Default checkbox box corner radius in logical px.
    pub const CHECKBOX_RADIUS_PX: u16 = 5;
    /// Default unchecked box border width in logical px.
    pub const CHECKBOX_BORDER_PX: u16 = 2;
    /// Default active accent fill RGBA word (`#2563EB`).
    pub const CHECKBOX_ACCENT_RGBA: u64 = 0xFFEB_6325;
    /// Default unchecked border RGBA word (`#94A3B8`).
    pub const CHECKBOX_BORDER_RGBA: u64 = 0xFFB8_A394;
    /// Default checkmark / indeterminate dash foreground RGBA word (`#FFFFFF`).
    pub const CHECKBOX_CHECK_RGBA: u64 = 0xFFFF_FFFF;
    /// Default unchecked interior fill RGBA word (transparent).
    pub const CHECKBOX_FILL_RGBA: u64 = 0x0000_0000;
    /// Default disabled border / muted tint RGBA word (`#94A3B8` at 50% alpha).
    pub const CHECKBOX_DISABLED_RGBA: u64 = 0x80B8_A394;
}

const _: () = {
    assert!(CHECKBOX_ACCENT_RGBA == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(CHECKBOX_BORDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(CHECKBOX_CHECK_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(CHECKBOX_FILL_RGBA == Rgba::TRANSPARENT.to_word() as u64);
    assert!(CHECKBOX_DISABLED_RGBA == Rgba::new(0x94, 0xA3, 0xB8, 0x80).to_word() as u64);
};

/// Default logical checkbox box width and height in px.
#[inline]
pub const fn checkbox_box_size() -> f32 {
    CHECKBOX_BOX_SIZE_PX as f32
}

/// Default logical checkbox corner radius in px.
#[inline]
pub const fn checkbox_corner_radius() -> f32 {
    CHECKBOX_RADIUS_PX as f32
}

/// Default logical unchecked checkbox border width in px.
#[inline]
pub const fn checkbox_border_width() -> f32 {
    CHECKBOX_BORDER_PX as f32
}

/// Default active accent fill color.
#[inline]
pub const fn checkbox_accent_color() -> Rgba {
    Rgba(CHECKBOX_ACCENT_RGBA as u32)
}

/// Default unchecked border color.
#[inline]
pub const fn checkbox_border_color() -> Rgba {
    Rgba(CHECKBOX_BORDER_RGBA as u32)
}

/// Default checkmark / indeterminate dash stroke color.
#[inline]
pub const fn checkbox_check_color() -> Rgba {
    Rgba(CHECKBOX_CHECK_RGBA as u32)
}

/// Default unchecked interior fill color.
#[inline]
pub const fn checkbox_fill_color() -> Rgba {
    Rgba(CHECKBOX_FILL_RGBA as u32)
}

/// Default disabled muted color.
#[inline]
pub const fn checkbox_disabled_color() -> Rgba {
    Rgba(CHECKBOX_DISABLED_RGBA as u32)
}
