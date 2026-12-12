//! Single-source cross-host default context menu geometry, timing, and colors
//! (`CONTEXT_MENU_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Default geometry, touch long-press timing, and RGBA palette for `nv.context_menu`.
    pub policy CONTEXT_MENU_POLICY = "context-menu" in PolicyHome::Module("context-menu"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/context-menu/cxx/include/nv/context_menu/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/context-menu/apple/Sources/NativeViewContextMenuApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/context-menu/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/context-menu/dart/lib/",
        },
    ];
    /// Minimum menu surface width in logical px.
    pub const CONTEXT_MENU_MIN_WIDTH_PX: u16 = 180;
    /// Maximum menu surface width in logical px.
    pub const CONTEXT_MENU_MAX_WIDTH_PX: u16 = 320;
    /// Default single-line menu item row height in logical px.
    pub const CONTEXT_MENU_ITEM_HEIGHT_PX: u16 = 32;
    /// Default visual separator row height in logical px.
    pub const CONTEXT_MENU_SEPARATOR_HEIGHT_PX: u16 = 9;
    /// Default menu surface corner radius in logical px.
    pub const CONTEXT_MENU_CORNER_RADIUS_PX: u16 = 10;
    /// Vertical padding at top and bottom of menu surface in logical px.
    pub const CONTEXT_MENU_PADDING_Y_PX: u16 = 6;
    /// Horizontal padding inside each menu item row in logical px.
    pub const CONTEXT_MENU_PADDING_X_PX: u16 = 12;
    /// Minimum edge inset from viewport bounds when clamping menu coordinates in logical px.
    pub const CONTEXT_MENU_VIEWPORT_MARGIN_PX: u16 = 8;
    /// Default touch long-press trigger duration in milliseconds.
    pub const CONTEXT_MENU_LONG_PRESS_MS: u16 = 500;
    /// Default lifted preview corner radius in logical px.
    pub const CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX: u16 = 14;
    /// Light-scheme menu surface background RGBA word (`#FFFFFF`).
    pub const CONTEXT_MENU_BG_RGBA: u64 = 0xFFFF_FFFF;
    /// Light-scheme menu surface border RGBA word (`#CBD5E1`).
    pub const CONTEXT_MENU_BORDER_RGBA: u64 = 0xFFE1_D5CB;
    /// Light-scheme primary item text RGBA word (`#0F172A`).
    pub const CONTEXT_MENU_TEXT_RGBA: u64 = 0xFF2A_170F;
    /// Light-scheme subtitle/secondary text RGBA word (`#64748B`).
    pub const CONTEXT_MENU_SUBTITLE_RGBA: u64 = 0xFF8B_7464;
    /// Light-scheme hovered/active item background RGBA word (`#EFF6FF`).
    pub const CONTEXT_MENU_HOVER_BG_RGBA: u64 = 0xFFFF_F6EF;
    /// Light-scheme destructive action text RGBA word (`#DC2626`).
    pub const CONTEXT_MENU_DESTRUCTIVE_RGBA: u64 = 0xFF26_26DC;
    /// Light-scheme separator rule RGBA word (`#E2E8F0`).
    pub const CONTEXT_MENU_SEPARATOR_RGBA: u64 = 0xFFF0_E8E2;
    /// Dark-scheme menu surface background RGBA word (`#1E293B`).
    pub const CONTEXT_MENU_DARK_BG_RGBA: u64 = 0xFF3B_291E;
    /// Dark-scheme menu surface border RGBA word (`#334155`).
    pub const CONTEXT_MENU_DARK_BORDER_RGBA: u64 = 0xFF55_4133;
    /// Dark-scheme primary item text RGBA word (`#F8FAFC`).
    pub const CONTEXT_MENU_DARK_TEXT_RGBA: u64 = 0xFFFC_FAF8;
    /// Dark-scheme subtitle/secondary text RGBA word (`#94A3B8`).
    pub const CONTEXT_MENU_DARK_SUBTITLE_RGBA: u64 = 0xFFB8_A394;
    /// Dark-scheme hovered/active item background RGBA word (`#334155`).
    pub const CONTEXT_MENU_DARK_HOVER_BG_RGBA: u64 = 0xFF55_4133;
    /// Dark-scheme destructive action text RGBA word (`#F87171`).
    pub const CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA: u64 = 0xFF71_71F8;
    /// Dark-scheme separator rule RGBA word (`#334155`).
    pub const CONTEXT_MENU_DARK_SEPARATOR_RGBA: u64 = 0xFF55_4133;
    /// Disabled item opacity percentage (`45` = `0.45`).
    pub const CONTEXT_MENU_DISABLED_ALPHA_PCT: u16 = 45;
}

const _: () = {
    assert!(CONTEXT_MENU_BG_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(CONTEXT_MENU_BORDER_RGBA == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(CONTEXT_MENU_TEXT_RGBA == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(CONTEXT_MENU_SUBTITLE_RGBA == Rgba::rgb(0x64, 0x74, 0x8B).to_word() as u64);
    assert!(CONTEXT_MENU_HOVER_BG_RGBA == Rgba::rgb(0xEF, 0xF6, 0xFF).to_word() as u64);
    assert!(CONTEXT_MENU_DESTRUCTIVE_RGBA == Rgba::rgb(0xDC, 0x26, 0x26).to_word() as u64);
    assert!(CONTEXT_MENU_SEPARATOR_RGBA == Rgba::rgb(0xE2, 0xE8, 0xF0).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_BG_RGBA == Rgba::rgb(0x1E, 0x29, 0x3B).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_BORDER_RGBA == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_TEXT_RGBA == Rgba::rgb(0xF8, 0xFA, 0xFC).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_SUBTITLE_RGBA == Rgba::rgb(0x94, 0xA3, 0xB8).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_HOVER_BG_RGBA == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA == Rgba::rgb(0xF8, 0x71, 0x71).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_SEPARATOR_RGBA == Rgba::rgb(0x33, 0x41, 0x55).to_word() as u64);
};

/// Minimum menu surface width in logical px (`180.0`).
#[inline]
pub const fn menu_min_width() -> f32 {
    CONTEXT_MENU_MIN_WIDTH_PX as f32
}

/// Maximum menu surface width in logical px (`320.0`).
#[inline]
pub const fn menu_max_width() -> f32 {
    CONTEXT_MENU_MAX_WIDTH_PX as f32
}

/// Single-line menu item row height in logical px (`32.0`).
#[inline]
pub const fn menu_item_height() -> f32 {
    CONTEXT_MENU_ITEM_HEIGHT_PX as f32
}

/// Separator row height in logical px (`9.0`).
#[inline]
pub const fn menu_separator_height() -> f32 {
    CONTEXT_MENU_SEPARATOR_HEIGHT_PX as f32
}

/// Menu surface corner radius in logical px (`10.0`).
#[inline]
pub const fn menu_corner_radius() -> f32 {
    CONTEXT_MENU_CORNER_RADIUS_PX as f32
}

/// Vertical menu surface padding in logical px (`6.0`).
#[inline]
pub const fn menu_padding_y() -> f32 {
    CONTEXT_MENU_PADDING_Y_PX as f32
}

/// Horizontal menu item padding in logical px (`12.0`).
#[inline]
pub const fn menu_padding_x() -> f32 {
    CONTEXT_MENU_PADDING_X_PX as f32
}

/// Viewport clamp margin in logical px (`8.0`).
#[inline]
pub const fn menu_viewport_margin() -> f32 {
    CONTEXT_MENU_VIEWPORT_MARGIN_PX as f32
}

/// Disabled alpha multiplier in `[0.0, 1.0]` (`0.45`).
#[inline]
pub const fn menu_disabled_alpha() -> f32 {
    (CONTEXT_MENU_DISABLED_ALPHA_PCT as f32) / 100.0
}

/// Menu surface background color for `is_dark`.
#[inline]
pub const fn menu_bg_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_BG_RGBA as u32
    } else {
        CONTEXT_MENU_BG_RGBA as u32
    })
}

/// Menu surface border color for `is_dark`.
#[inline]
pub const fn menu_border_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_BORDER_RGBA as u32
    } else {
        CONTEXT_MENU_BORDER_RGBA as u32
    })
}

/// Primary item text color for `is_dark`.
#[inline]
pub const fn menu_text_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_TEXT_RGBA as u32
    } else {
        CONTEXT_MENU_TEXT_RGBA as u32
    })
}

/// Subtitle/secondary item text color for `is_dark`.
#[inline]
pub const fn menu_subtitle_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_SUBTITLE_RGBA as u32
    } else {
        CONTEXT_MENU_SUBTITLE_RGBA as u32
    })
}

/// Hovered/active item row fill color for `is_dark`.
#[inline]
pub const fn menu_hover_bg_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_HOVER_BG_RGBA as u32
    } else {
        CONTEXT_MENU_HOVER_BG_RGBA as u32
    })
}

/// Destructive item foreground color for `is_dark`.
#[inline]
pub const fn menu_destructive_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA as u32
    } else {
        CONTEXT_MENU_DESTRUCTIVE_RGBA as u32
    })
}

/// Separator line color for `is_dark`.
#[inline]
pub const fn menu_separator_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark {
        CONTEXT_MENU_DARK_SEPARATOR_RGBA as u32
    } else {
        CONTEXT_MENU_SEPARATOR_RGBA as u32
    })
}

/// Clamps a popup anchor `(x, y)` with size `(menu_w, menu_h)` inside viewport `(view_w, view_h)`
/// respecting `CONTEXT_MENU_VIEWPORT_MARGIN_PX`.
#[inline]
pub fn clamp_menu_origin(
    x: f32,
    y: f32,
    menu_w: f32,
    menu_h: f32,
    view_w: f32,
    view_h: f32,
) -> (f32, f32) {
    let margin = menu_viewport_margin();
    let max_x = (view_w - menu_w - margin).max(margin);
    let max_y = (view_h - menu_h - margin).max(margin);
    let cx = if x.is_finite() {
        x.clamp(margin, max_x)
    } else {
        margin
    };
    let cy = if y.is_finite() {
        y.clamp(margin, max_y)
    } else {
        margin
    };
    (cx, cy)
}
