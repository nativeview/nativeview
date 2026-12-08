//! Single-source cross-host default time picker geometry and light/dark colors
//! (`TIME_PICKER_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `[u64; 2]`
//! `[light, dark]` tables so every target language (`C`, `Swift`, `Java`, `Dart`, `TypeScript`)
//! receives every color word losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and light/dark RGBA colors for standalone `nv.time_picker` controls.
    pub policy TIME_PICKER_POLICY = "time-picker" in PolicyHome::Module("time-picker"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/time-picker/cxx/include/nv/time_picker/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/time-picker/apple/Sources/NativeViewTimePickerApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/time-picker/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/time-picker/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/time-picker/ts/",
        },
    ];
    /// Default trigger box width in logical px.
    pub const TIME_PICKER_DEFAULT_WIDTH_PX: u16 = 156;
    /// Default trigger box height in logical px.
    pub const TIME_PICKER_DEFAULT_HEIGHT_PX: u16 = 36;
    /// Minimum trigger box width in logical px (`AvailableSpace::MinContent` floor).
    pub const TIME_PICKER_MIN_WIDTH_PX: u16 = 100;
    /// Default trigger box corner radius in logical px.
    pub const TIME_PICKER_CORNER_RADIUS_PX: u16 = 8;
    /// Default trigger box border width in logical px.
    pub const TIME_PICKER_BORDER_WIDTH_PX: u16 = 1;
    /// Default horizontal content padding in logical px.
    pub const TIME_PICKER_PADDING_X_PX: u16 = 12;
    /// Default trailing clock icon size in logical px.
    pub const TIME_PICKER_ICON_SIZE_PX: u16 = 16;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const TIME_PICKER_DISABLED_ALPHA_PCT: u16 = 50;
    /// Trigger surface background RGBA words (`[light: #FFFFFF, dark: #1E293B]`).
    pub const TIME_PICKER_SURFACE_RGBA: [u64; 2] = [0xFFFF_FFFF, 0xFF3B_291E];
    /// Trigger border stroke RGBA words (`[light: #94A3B8, dark: #475569]`).
    pub const TIME_PICKER_BORDER_RGBA: [u64; 2] = [0xFFB8_A394, 0xFF69_5547];
    /// Formatted time text RGBA words (`[light: #0F172A, dark: #F8FAFC]`).
    pub const TIME_PICKER_TEXT_RGBA: [u64; 2] = [0xFF2A_170F, 0xFFFC_FAF8];
    /// Placeholder text RGBA words (`[light: #64748B, dark: #94A3B8]`).
    pub const TIME_PICKER_PLACEHOLDER_RGBA: [u64; 2] = [0xFF8B_7464, 0xFFB8_A394];
    /// Trailing clock icon RGBA words (`[light: #64748B, dark: #94A3B8]`).
    pub const TIME_PICKER_ICON_RGBA: [u64; 2] = [0xFF8B_7464, 0xFFB8_A394];
    /// Default accent tint RGBA words (`[light: #2563EB, dark: #3B82F6]`).
    pub const TIME_PICKER_TINT_RGBA: [u64; 2] = [0xFFEB_6325, 0xFFF6_823B];
}

const _: () = {
    assert!(TIME_PICKER_SURFACE_RGBA[0] == Rgba::WHITE.to_word() as u64);
    assert!(TIME_PICKER_SURFACE_RGBA[1] == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(TIME_PICKER_BORDER_RGBA[0] == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(TIME_PICKER_BORDER_RGBA[1] == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(TIME_PICKER_TEXT_RGBA[0] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(TIME_PICKER_TEXT_RGBA[1] == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(TIME_PICKER_PLACEHOLDER_RGBA[0] == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(TIME_PICKER_PLACEHOLDER_RGBA[1] == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(TIME_PICKER_ICON_RGBA[0] == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(TIME_PICKER_ICON_RGBA[1] == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(TIME_PICKER_TINT_RGBA[0] == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(TIME_PICKER_TINT_RGBA[1] == Rgba::rgb(0x3B, 0x82, 0xF6).to_word() as u64);
};

/// Default trigger box width in logical px (`156px`).
#[inline]
pub const fn time_picker_default_width() -> f32 {
    TIME_PICKER_DEFAULT_WIDTH_PX as f32
}

/// Default trigger box height in logical px (`36px`).
#[inline]
pub const fn time_picker_default_height() -> f32 {
    TIME_PICKER_DEFAULT_HEIGHT_PX as f32
}

/// Minimum trigger box width in logical px (`100px`).
#[inline]
pub const fn time_picker_min_width() -> f32 {
    TIME_PICKER_MIN_WIDTH_PX as f32
}

/// Default trigger box corner radius in logical px (`8px`).
#[inline]
pub const fn time_picker_corner_radius() -> f32 {
    TIME_PICKER_CORNER_RADIUS_PX as f32
}

/// Default trigger box border width in logical px (`1px`).
#[inline]
pub const fn time_picker_border_width() -> f32 {
    TIME_PICKER_BORDER_WIDTH_PX as f32
}

/// Default horizontal content padding in logical px (`12px`).
#[inline]
pub const fn time_picker_padding_x() -> f32 {
    TIME_PICKER_PADDING_X_PX as f32
}

/// Default trailing clock icon size in logical px (`16px`).
#[inline]
pub const fn time_picker_icon_size() -> f32 {
    TIME_PICKER_ICON_SIZE_PX as f32
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn time_picker_disabled_alpha() -> f32 {
    (TIME_PICKER_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Default trigger surface fill color for light (`dark == false`) or dark (`dark == true`) themes.
#[inline]
pub const fn time_picker_surface_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_SURFACE_RGBA[dark as usize] as u32)
}

/// Default trigger border stroke color for light or dark themes.
#[inline]
pub const fn time_picker_border_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_BORDER_RGBA[dark as usize] as u32)
}

/// Default formatted time text color for light or dark themes.
#[inline]
pub const fn time_picker_text_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_TEXT_RGBA[dark as usize] as u32)
}

/// Default placeholder text color for light or dark themes.
#[inline]
pub const fn time_picker_placeholder_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_PLACEHOLDER_RGBA[dark as usize] as u32)
}

/// Default clock icon color for light or dark themes.
#[inline]
pub const fn time_picker_icon_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_ICON_RGBA[dark as usize] as u32)
}

/// Default accent tint color for light or dark themes.
#[inline]
pub const fn time_picker_tint_color(dark: bool) -> Rgba {
    Rgba(TIME_PICKER_TINT_RGBA[dark as usize] as u32)
}
