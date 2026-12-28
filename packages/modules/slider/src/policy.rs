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
    /// Default resting fluid capsule track thickness in logical px (`SliderStyle::Fluid`).
    pub const SLIDER_FLUID_REST_THICKNESS_PX: u16 = 7;
    /// Default expanded fluid capsule track thickness while pressed/dragging (`expansionFactor = 2`).
    pub const SLIDER_FLUID_EXPANDED_THICKNESS_PX: u16 = 14;
    /// Default maximum edge rubber-band stretch in logical px (`stretchLimit = 17`).
    pub const SLIDER_FLUID_STRETCH_LIMIT_PX: u16 = 17;
    /// Classic Apple rubber-band resistance coefficient in thousandths (`0.55`).
    pub const SLIDER_FLUID_RUBBER_BAND_COEFF_MILLE: u16 = 550;
    /// Default maximum nudge displacement in logical px for flanking icons at full edge stretch.
    pub const SLIDER_FLUID_ICON_NUDGE_PX: u16 = 8;
    /// Default volume-conserving cross-axis thinning ratio in thousandths (`0.14` = 14%) at full edge stretch.
    pub const SLIDER_FLUID_THINNING_MILLE: u16 = 140;
    /// Default circular tick mark diameter in logical px when `tick_count >= 2`.
    pub const SLIDER_TICK_DIAMETER_PX: u16 = 4;
    /// Maximum number of individual tick marks rendered per slider track across all platform leaves.
    pub const SLIDER_MAX_RENDERED_TICKS: u16 = 128;
    /// Default active fill RGBA word (`#2563EB`).
    pub const SLIDER_FILL_RGBA: u64 = 0xFFEB_6325;
    /// Default inactive track rail RGBA word (`#E2E8F0`).
    pub const SLIDER_TRACK_RGBA: u64 = 0xFFF0_E8E2;
    /// Default dark-mode inactive track rail RGBA word (`#334155`).
    pub const SLIDER_DARK_TRACK_RGBA: u64 = 0xFF55_4133;
    /// Default thumb fill RGBA word (`#FFFFFF`).
    pub const SLIDER_THUMB_RGBA: u64 = 0xFFFF_FFFF;
    /// Default thumb border stroke RGBA word (`#94A3B8`).
    pub const SLIDER_THUMB_BORDER_RGBA: u64 = 0xFFB8_A394;
    /// Default dark-mode thumb border stroke RGBA word (`#475569`).
    pub const SLIDER_DARK_THUMB_BORDER_RGBA: u64 = 0xFF69_5547;
    /// Default disabled muted RGBA word (`#94A3B8` at 50% alpha).
    pub const SLIDER_DISABLED_RGBA: u64 = 0x80B8_A394;
}

const _: () = {
    assert!(SLIDER_FILL_RGBA == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(SLIDER_TRACK_RGBA == Rgba::rgb(0xE2, 0xE8, 0xF0).to_word() as u64);
    assert!(SLIDER_DARK_TRACK_RGBA == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
    assert!(SLIDER_THUMB_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(SLIDER_THUMB_BORDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(SLIDER_DARK_THUMB_BORDER_RGBA == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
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

/// Default resting fluid capsule track thickness in logical px (`7px`).
#[inline]
pub const fn slider_fluid_rest_thickness() -> f32 {
    SLIDER_FLUID_REST_THICKNESS_PX as f32
}

/// Default expanded fluid capsule track thickness while pressed/dragging (`14px`).
#[inline]
pub const fn slider_fluid_expanded_thickness() -> f32 {
    SLIDER_FLUID_EXPANDED_THICKNESS_PX as f32
}

/// Default maximum fluid edge rubber-band stretch in logical px (`17px`).
#[inline]
pub const fn slider_fluid_stretch_limit() -> f32 {
    SLIDER_FLUID_STRETCH_LIMIT_PX as f32
}

/// Default maximum flanking icon nudge displacement in logical px (`8px`).
#[inline]
pub const fn slider_fluid_icon_nudge() -> f32 {
    SLIDER_FLUID_ICON_NUDGE_PX as f32
}

/// Default volume-conserving fluid cross-axis thinning ratio at full edge stretch (`0.14`).
#[inline]
pub const fn slider_fluid_thinning() -> f32 {
    SLIDER_FLUID_THINNING_MILLE as f32 / 1000.0
}

/// Default circular tick mark diameter in logical px (`4px`).
#[inline]
pub const fn slider_tick_diameter() -> f32 {
    SLIDER_TICK_DIAMETER_PX as f32
}

/// Maximum number of tick marks rendered per slider track (`128`).
#[inline]
pub const fn slider_max_rendered_ticks() -> u16 {
    SLIDER_MAX_RENDERED_TICKS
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

/// Default dark-mode inactive track rail color.
#[inline]
pub const fn slider_dark_track_color() -> Rgba {
    Rgba(SLIDER_DARK_TRACK_RGBA as u32)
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

/// Default dark-mode circular thumb border stroke color.
#[inline]
pub const fn slider_dark_thumb_border_color() -> Rgba {
    Rgba(SLIDER_DARK_THUMB_BORDER_RGBA as u32)
}

/// Default disabled muted color.
#[inline]
pub const fn slider_disabled_color() -> Rgba {
    Rgba(SLIDER_DISABLED_RGBA as u32)
}
