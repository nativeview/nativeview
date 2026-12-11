//! Single-source cross-host default date picker geometry and colors (`DATE_PICKER_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and RGBA colors for standalone `nv.date_picker` controls.
    pub policy DATE_PICKER_POLICY = "date-picker" in PolicyHome::Module("date-picker"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/date-picker/cxx/include/nv/date_picker/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/date-picker/apple/Sources/NativeViewDatePickerApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/date-picker/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/date-picker/dart/lib/",
        },
    ];
    /// Default trigger box width in logical px.
    pub const DATE_PICKER_DEFAULT_WIDTH_PX: u16 = 160;
    /// Default trigger box height in logical px.
    pub const DATE_PICKER_DEFAULT_HEIGHT_PX: u16 = 36;
    /// Minimum trigger box width in logical px (`AvailableSpace::MinContent` floor).
    pub const DATE_PICKER_MIN_WIDTH_PX: u16 = 100;
    /// Default trigger box corner radius in logical px.
    pub const DATE_PICKER_CORNER_RADIUS_PX: u16 = 6;
    /// Default horizontal content padding in logical px.
    pub const DATE_PICKER_PADDING_X_PX: u16 = 10;
    /// Default trailing calendar icon size in logical px.
    pub const DATE_PICKER_ICON_SIZE_PX: u16 = 16;
    /// Default trigger background RGBA word (`#FFFFFF`).
    pub const DATE_PICKER_BG_RGBA: u64 = 0xFFFF_FFFF;
    /// Default trigger border stroke RGBA word (`#94A3B8`).
    pub const DATE_PICKER_BORDER_RGBA: u64 = 0xFFB8_A394;
    /// Default date text RGBA word (`#0F172A`).
    pub const DATE_PICKER_TEXT_RGBA: u64 = 0xFF2A_170F;
    /// Default placeholder text RGBA word (`#64748B`).
    pub const DATE_PICKER_PLACEHOLDER_RGBA: u64 = 0xFF8B_7464;
    /// Default dark-scheme trigger background RGBA word (`#1E293B`).
    pub const DATE_PICKER_DARK_BG_RGBA: u64 = 0xFF3B_291E;
    /// Default dark-scheme trigger border stroke RGBA word (`#475569`).
    pub const DATE_PICKER_DARK_BORDER_RGBA: u64 = 0xFF69_5547;
    /// Default dark-scheme date text RGBA word (`#F8FAFC`).
    pub const DATE_PICKER_DARK_TEXT_RGBA: u64 = 0xFFFC_FAF8;
    /// Default dark-scheme placeholder text RGBA word (`#94A3B8`).
    pub const DATE_PICKER_DARK_PLACEHOLDER_RGBA: u64 = 0xFFB8_A394;
    /// Default accent tint RGBA word (`#2563EB`).
    pub const DATE_PICKER_TINT_RGBA: u64 = 0xFFEB_6325;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const DATE_PICKER_DISABLED_ALPHA_PCT: u16 = 50;
}

const _: () = {
    assert!(DATE_PICKER_BG_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(DATE_PICKER_BORDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(DATE_PICKER_TEXT_RGBA == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(DATE_PICKER_PLACEHOLDER_RGBA == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(DATE_PICKER_DARK_BG_RGBA == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(DATE_PICKER_DARK_BORDER_RGBA == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(DATE_PICKER_DARK_TEXT_RGBA == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(DATE_PICKER_DARK_PLACEHOLDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(DATE_PICKER_TINT_RGBA == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
};

/// Default trigger box width in logical px (`160px`).
#[inline]
pub const fn date_picker_default_width() -> f32 {
    DATE_PICKER_DEFAULT_WIDTH_PX as f32
}

/// Default trigger box height in logical px (`36px`).
#[inline]
pub const fn date_picker_default_height() -> f32 {
    DATE_PICKER_DEFAULT_HEIGHT_PX as f32
}

/// Minimum trigger box width in logical px (`100px`).
#[inline]
pub const fn date_picker_min_width() -> f32 {
    DATE_PICKER_MIN_WIDTH_PX as f32
}

/// Default trigger box corner radius in logical px (`6px`).
#[inline]
pub const fn date_picker_corner_radius() -> f32 {
    DATE_PICKER_CORNER_RADIUS_PX as f32
}

/// Default horizontal content padding in logical px (`10px`).
#[inline]
pub const fn date_picker_padding_x() -> f32 {
    DATE_PICKER_PADDING_X_PX as f32
}

/// Default trailing calendar icon size in logical px (`16px`).
#[inline]
pub const fn date_picker_icon_size() -> f32 {
    DATE_PICKER_ICON_SIZE_PX as f32
}

/// Default trigger box background color for `is_dark`.
#[inline]
pub const fn date_picker_surface_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        DATE_PICKER_DARK_BG_RGBA as u32
    } else {
        DATE_PICKER_BG_RGBA as u32
    })
}

/// Default trigger box border color for `is_dark`.
#[inline]
pub const fn date_picker_border_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        DATE_PICKER_DARK_BORDER_RGBA as u32
    } else {
        DATE_PICKER_BORDER_RGBA as u32
    })
}

/// Default formatted date text color for `is_dark`.
#[inline]
pub const fn date_picker_text_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        DATE_PICKER_DARK_TEXT_RGBA as u32
    } else {
        DATE_PICKER_TEXT_RGBA as u32
    })
}

/// Default placeholder text color for `is_dark`.
#[inline]
pub const fn date_picker_placeholder_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        DATE_PICKER_DARK_PLACEHOLDER_RGBA as u32
    } else {
        DATE_PICKER_PLACEHOLDER_RGBA as u32
    })
}

/// Default trigger box background color.
#[inline]
pub const fn date_picker_bg_color() -> Rgba {
    Rgba(DATE_PICKER_BG_RGBA as u32)
}

/// Default trigger box border color.
#[inline]
pub const fn date_picker_border_color() -> Rgba {
    Rgba(DATE_PICKER_BORDER_RGBA as u32)
}

/// Default formatted date text color.
#[inline]
pub const fn date_picker_text_color() -> Rgba {
    Rgba(DATE_PICKER_TEXT_RGBA as u32)
}

/// Default placeholder text color.
#[inline]
pub const fn date_picker_placeholder_color() -> Rgba {
    Rgba(DATE_PICKER_PLACEHOLDER_RGBA as u32)
}

/// Default accent tint color.
#[inline]
pub const fn date_picker_tint_color() -> Rgba {
    Rgba(DATE_PICKER_TINT_RGBA as u32)
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn date_picker_disabled_alpha() -> f32 {
    (DATE_PICKER_DISABLED_ALPHA_PCT as f32) / 100.0
}
