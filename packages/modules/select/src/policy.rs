//! Single-source cross-host default select geometry and colors (`SELECT_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry and RGBA colors for standalone `nv.select` controls.
    pub policy SELECT_POLICY = "select" in PolicyHome::Module("select"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/select/cxx/include/nv/select/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/select/apple/Sources/NativeViewSelectApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/select/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/select/dart/lib/",
        },
    ];
    /// Default trigger box height in logical px.
    pub const SELECT_DEFAULT_HEIGHT_PX: u16 = 36;
    /// Minimum trigger box width in logical px (`AvailableSpace::MinContent` floor).
    pub const SELECT_MIN_WIDTH_PX: u16 = 64;
    /// Default trigger box corner radius in logical px.
    pub const SELECT_CORNER_RADIUS_PX: u16 = 6;
    /// Maximum popup menu corner radius in logical px (prevents pill triggers from clipping rows).
    pub const SELECT_POPUP_MAX_RADIUS_PX: u16 = 12;
    /// Default horizontal content padding in logical px.
    pub const SELECT_PADDING_X_PX: u16 = 10;
    /// Default trailing chevron glyph size in logical px.
    pub const SELECT_CHEVRON_SIZE_PX: u16 = 14;
    /// Gap between the trigger label and the chevron in logical px.
    pub const SELECT_CHEVRON_GAP_PX: u16 = 6;
    /// Trigger label font size in logical px when `Typography::font_size` is not authored.
    pub const SELECT_FONT_SIZE_PX: u16 = 14;
    /// Default trigger background RGBA word (`#FFFFFF`).
    pub const SELECT_BG_RGBA: u64 = 0xFFFF_FFFF;
    /// Default trigger border stroke RGBA word (`#94A3B8`).
    pub const SELECT_BORDER_RGBA: u64 = 0xFFB8_A394;
    /// Default selected option text RGBA word (`#0F172A`).
    pub const SELECT_TEXT_RGBA: u64 = 0xFF2A_170F;
    /// Default placeholder text RGBA word (`#64748B`).
    pub const SELECT_PLACEHOLDER_RGBA: u64 = 0xFF8B_7464;
    /// Default dark-scheme trigger background RGBA word (`#1E293B`).
    pub const SELECT_DARK_BG_RGBA: u64 = 0xFF3B_291E;
    /// Default dark-scheme trigger border stroke RGBA word (`#475569`).
    pub const SELECT_DARK_BORDER_RGBA: u64 = 0xFF69_5547;
    /// Default dark-scheme selected option text RGBA word (`#F8FAFC`).
    pub const SELECT_DARK_TEXT_RGBA: u64 = 0xFFFC_FAF8;
    /// Default dark-scheme placeholder text RGBA word (`#94A3B8`).
    pub const SELECT_DARK_PLACEHOLDER_RGBA: u64 = 0xFFB8_A394;
    /// Default accent tint RGBA word (`#2563EB`).
    pub const SELECT_TINT_RGBA: u64 = 0xFFEB_6325;
    /// Disabled opacity percentage (`50` = `0.5`).
    pub const SELECT_DISABLED_ALPHA_PCT: u16 = 50;
}

const _: () = {
    assert!(SELECT_BG_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(SELECT_BORDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(SELECT_TEXT_RGBA == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(SELECT_PLACEHOLDER_RGBA == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(SELECT_DARK_BG_RGBA == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(SELECT_DARK_BORDER_RGBA == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(SELECT_DARK_TEXT_RGBA == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(SELECT_DARK_PLACEHOLDER_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(SELECT_TINT_RGBA == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
};

/// Default trigger box height in logical px (`36px`).
#[inline]
pub const fn select_default_height() -> f32 {
    SELECT_DEFAULT_HEIGHT_PX as f32
}

/// Minimum trigger box width in logical px (`64px`).
#[inline]
pub const fn select_min_width() -> f32 {
    SELECT_MIN_WIDTH_PX as f32
}

/// Gap between the trigger label and the chevron in logical px (`6px`).
#[inline]
pub const fn select_chevron_gap() -> f32 {
    SELECT_CHEVRON_GAP_PX as f32
}

/// Trigger label font size in logical px when not authored (`14px`).
#[inline]
pub const fn select_font_size() -> f32 {
    SELECT_FONT_SIZE_PX as f32
}

/// Default trigger box corner radius in logical px (`6px`).
#[inline]
pub const fn select_corner_radius() -> f32 {
    SELECT_CORNER_RADIUS_PX as f32
}

/// Default horizontal content padding in logical px (`10px`).
#[inline]
pub const fn select_padding_x() -> f32 {
    SELECT_PADDING_X_PX as f32
}

/// Default trailing chevron size in logical px (`14px`).
#[inline]
pub const fn select_chevron_size() -> f32 {
    SELECT_CHEVRON_SIZE_PX as f32
}

/// Default trigger box background color for `is_dark`.
#[inline]
pub const fn select_surface_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        SELECT_DARK_BG_RGBA as u32
    } else {
        SELECT_BG_RGBA as u32
    })
}

/// Default trigger box border color for `is_dark`.
#[inline]
pub const fn select_border_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        SELECT_DARK_BORDER_RGBA as u32
    } else {
        SELECT_BORDER_RGBA as u32
    })
}

/// Default selected label text color for `is_dark`.
#[inline]
pub const fn select_text_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        SELECT_DARK_TEXT_RGBA as u32
    } else {
        SELECT_TEXT_RGBA as u32
    })
}

/// Default placeholder text color for `is_dark`.
#[inline]
pub const fn select_placeholder_color_for(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        SELECT_DARK_PLACEHOLDER_RGBA as u32
    } else {
        SELECT_PLACEHOLDER_RGBA as u32
    })
}

/// Default trigger box background color.
#[inline]
pub const fn select_bg_color() -> Rgba {
    Rgba(SELECT_BG_RGBA as u32)
}

/// Default trigger box border color.
#[inline]
pub const fn select_border_color() -> Rgba {
    Rgba(SELECT_BORDER_RGBA as u32)
}

/// Default selected label text color.
#[inline]
pub const fn select_text_color() -> Rgba {
    Rgba(SELECT_TEXT_RGBA as u32)
}

/// Default placeholder text color.
#[inline]
pub const fn select_placeholder_color() -> Rgba {
    Rgba(SELECT_PLACEHOLDER_RGBA as u32)
}

/// Default accent tint color.
#[inline]
pub const fn select_tint_color() -> Rgba {
    Rgba(SELECT_TINT_RGBA as u32)
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.5`).
#[inline]
pub const fn select_disabled_alpha() -> f32 {
    (SELECT_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Preferred border-box trigger width for a label `text_w` wide: the label, the chevron chrome
/// (default padding topped up past `explicit_padding_x`) and `inset_x`, floored at the minimum
/// width. Mirrored by C++ `nv::select::preferred_trigger_width`.
#[inline]
#[must_use]
pub fn select_preferred_width(text_w: f32, inset_x: f32, explicit_padding_x: f32) -> f32 {
    let topped_up_padding = (select_padding_x() * 2.0 - explicit_padding_x).max(0.0);
    let chrome = select_chevron_size() + select_chevron_gap() + topped_up_padding;
    (text_w + chrome + inset_x).max(select_min_width())
}
