//! Single-source cross-host default slider geometry and colors (`SLIDER_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and RGBA colors for standalone `nv.slider` controls.
    pub policy SLIDER_POLICY = "slider" in PolicyHome::Module("slider"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/slider/cxx/include/nv/slider/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/slider/apple/Sources/NativeViewSliderApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/slider/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/slider/dart/lib/",
        },
    ];
    /// Default primary-axis slider length in logical px (`width` horizontal / `height` vertical).
    pub const SLIDER_DEFAULT_LENGTH_PX: u16 = 160;
    /// Default cross-axis interactive thickness in logical px (`height` horizontal / `width` vertical).
    pub const SLIDER_THICKNESS_PX: u16 = 28;
    /// Default slider rail thickness in logical px.
    pub const SLIDER_RAIL_THICKNESS_PX: u16 = 4;
    /// Default circular thumb diameter in logical px.
    pub const SLIDER_THUMB_DIAMETER_PX: u16 = 20;
    /// Default active fill RGBA word (`#2563EB`).
    pub const SLIDER_FILL_RGBA: u64 = 0xFFEB_6325;
    /// Default inactive track rail RGBA word (`#E2E8F0`).
    pub const SLIDER_TRACK_RGBA: u64 = 0xFFF0_E8E2;
    /// Default thumb fill RGBA word (`#FFFFFF`).
    pub const SLIDER_THUMB_RGBA: u64 = 0xFFFF_FFFF;
    /// Default thumb border stroke RGBA word (`#94A3B8`).
    pub const SLIDER_THUMB_BORDER_RGBA: u64 = 0xFFB8_A394;
    /// Default disabled muted RGBA word (`#94A3B8` at 50% alpha).
    pub const SLIDER_DISABLED_RGBA: u64 = 0x80B8_A394;
}

const _: () = {
    assert!(SLIDER_FILL_RGBA == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(SLIDER_TRACK_RGBA == Rgba::rgb(0xE2, 0xE8, 0xF0).to_word() as u64);
    assert!(SLIDER_THUMB_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(SLIDER_THUMB_BORDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(SLIDER_DISABLED_RGBA == Rgba::new(0x94, 0xA3, 0xB8, 0x80).to_word() as u64);
};

/// Default primary-axis length in logical px (`160px`).
#[inline]
pub const fn slider_default_length() -> f32 {
    SLIDER_DEFAULT_LENGTH_PX as f32
}

/// Default cross-axis thickness in logical px (`28px`).
#[inline]
pub const fn slider_thickness() -> f32 {
    SLIDER_THICKNESS_PX as f32
}

/// Default rail thickness in logical px (`4px`).
#[inline]
pub const fn slider_rail_thickness() -> f32 {
    SLIDER_RAIL_THICKNESS_PX as f32
}

/// Default circular thumb diameter in logical px (`20px`).
#[inline]
pub const fn slider_thumb_diameter() -> f32 {
    SLIDER_THUMB_DIAMETER_PX as f32
}

/// Default active fill color.
#[inline]
pub const fn slider_fill_color() -> Rgba {
    Rgba(SLIDER_FILL_RGBA as u32)
}

/// Default inactive track rail color.
#[inline]
pub const fn slider_track_color() -> Rgba {
    Rgba(SLIDER_TRACK_RGBA as u32)
}

/// Default circular thumb fill color.
#[inline]
pub const fn slider_thumb_color() -> Rgba {
    Rgba(SLIDER_THUMB_RGBA as u32)
}

/// Default circular thumb border stroke color.
#[inline]
pub const fn slider_thumb_border_color() -> Rgba {
    Rgba(SLIDER_THUMB_BORDER_RGBA as u32)
}

/// Default disabled muted color.
#[inline]
pub const fn slider_disabled_color() -> Rgba {
    Rgba(SLIDER_DISABLED_RGBA as u32)
}
