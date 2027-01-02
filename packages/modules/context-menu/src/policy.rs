//! Single-source cross-host default context menu geometry, timing, and colors
//! (`CONTEXT_MENU_POLICY`, and `CONTEXT_MENU_PANEL_POLICY` for a menu that a host draws itself).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! constants so every target language (`C`, `Swift`, `Java`, `Dart`) receives every color word
//! losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// What every host applies to the menu of `nv.context_menu`, also one that shows the popup of its system.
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
    pub const CONTEXT_MENU_MIN_WIDTH_PX: u16 = 220;
    /// Maximum menu surface width in logical px.
    pub const CONTEXT_MENU_MAX_WIDTH_PX: u16 = 320;
    /// Single-line menu item row height in logical px when opened with a mouse or keyboard.
    pub const CONTEXT_MENU_ITEM_HEIGHT_PX: u16 = 32;
    /// Default visual separator row height in logical px.
    pub const CONTEXT_MENU_SEPARATOR_HEIGHT_PX: u16 = 9;
    /// Inset between the menu surface edge and its rows in logical px. Row highlights use
    /// `CONTEXT_MENU_CORNER_RADIUS_PX - CONTEXT_MENU_PADDING_Y_PX` so both corners stay concentric.
    pub const CONTEXT_MENU_PADDING_Y_PX: u16 = 4;
    /// Distance from the menu surface edge to row content in logical px.
    pub const CONTEXT_MENU_PADDING_X_PX: u16 = 12;
    /// Minimum edge inset from viewport bounds when clamping menu coordinates in logical px.
    pub const CONTEXT_MENU_VIEWPORT_MARGIN_PX: u16 = 8;
    /// Light-scheme subtitle/secondary text RGBA word (`#71717A`).
    pub const CONTEXT_MENU_SUBTITLE_RGBA: u64 = 0xFF7A_7171;
    /// Light-scheme destructive action text RGBA word (`#DC2626`).
    pub const CONTEXT_MENU_DESTRUCTIVE_RGBA: u64 = 0xFF26_26DC;
    /// Dark-scheme subtitle/secondary text RGBA word (`#A1A1AA`).
    pub const CONTEXT_MENU_DARK_SUBTITLE_RGBA: u64 = 0xFFAA_A1A1;
    /// Dark-scheme destructive action text RGBA word (`#F87171`).
    pub const CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA: u64 = 0xFF71_71F8;
    /// Disabled item opacity percentage (`45` = `0.45`).
    pub const CONTEXT_MENU_DISABLED_ALPHA_PCT: u16 = 45;
}

nativeview_abi::nv_policy! {
    /// The panel of a host that draws the menu itself. Android shows the popup of the system, which has a surface, colors and
    /// touch rows of its own.
    pub policy CONTEXT_MENU_PANEL_POLICY = "context-menu-panel" in PolicyHome::Module("context-menu"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/context-menu/cxx/include/nv/context_menu/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/context-menu/apple/Sources/NativeViewContextMenuApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/context-menu/dart/lib/",
        },
    ];
    /// Single-line menu item row height in logical px when opened by touch (minimum touch target).
    pub const CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX: u16 = 44;
    /// Default menu surface corner radius in logical px.
    pub const CONTEXT_MENU_CORNER_RADIUS_PX: u16 = 12;
    /// Default touch long-press trigger duration in milliseconds.
    pub const CONTEXT_MENU_LONG_PRESS_MS: u16 = nativeview_abi::runtime::LONG_PRESS_MS as u16;
    /// Default lifted preview corner radius in logical px.
    pub const CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX: u16 = 14;
    /// Light-scheme menu surface background RGBA word (`#FFFFFF`).
    pub const CONTEXT_MENU_BG_RGBA: u64 = 0xFFFF_FFFF;
    /// Light-scheme menu surface border RGBA word (`#000000` at 10%).
    pub const CONTEXT_MENU_BORDER_RGBA: u64 = 0x1A00_0000;
    /// Light-scheme primary item text RGBA word (`#18181B`).
    pub const CONTEXT_MENU_TEXT_RGBA: u64 = 0xFF1B_1818;
    /// Light-scheme hovered/active item background RGBA word (`#000000` at 6%).
    pub const CONTEXT_MENU_HOVER_BG_RGBA: u64 = 0x0F00_0000;
    /// Light-scheme separator rule RGBA word (`#000000` at 8%).
    pub const CONTEXT_MENU_SEPARATOR_RGBA: u64 = 0x1400_0000;
    /// Light-scheme RGBA word of the layer that dims the page under a touch menu (`#000000` at 20%).
    pub const CONTEXT_MENU_BACKDROP_RGBA: u64 = 0x3300_0000;
    /// Dark-scheme menu surface background RGBA word (`#232326`).
    pub const CONTEXT_MENU_DARK_BG_RGBA: u64 = 0xFF26_2323;
    /// Dark-scheme menu surface border RGBA word (`#FFFFFF` at 12%).
    pub const CONTEXT_MENU_DARK_BORDER_RGBA: u64 = 0x1FFF_FFFF;
    /// Dark-scheme primary item text RGBA word (`#FAFAFA`).
    pub const CONTEXT_MENU_DARK_TEXT_RGBA: u64 = 0xFFFA_FAFA;
    /// Dark-scheme hovered/active item background RGBA word (`#FFFFFF` at 9%).
    pub const CONTEXT_MENU_DARK_HOVER_BG_RGBA: u64 = 0x17FF_FFFF;
    /// Dark-scheme separator rule RGBA word (`#FFFFFF` at 9%).
    pub const CONTEXT_MENU_DARK_SEPARATOR_RGBA: u64 = 0x17FF_FFFF;
    /// Dark-scheme RGBA word of the layer that dims the page under a touch menu (`#000000` at 50%).
    pub const CONTEXT_MENU_DARK_BACKDROP_RGBA: u64 = 0x8000_0000;
}

const _: () = {
    assert!(CONTEXT_MENU_BG_RGBA == Rgba::WHITE.to_word() as u64);
    assert!(CONTEXT_MENU_BORDER_RGBA == Rgba::new(0, 0, 0, 0x1A).to_word() as u64);
    assert!(CONTEXT_MENU_TEXT_RGBA == Rgba::rgb(0x18, 0x18, 0x1B).to_word() as u64);
    assert!(CONTEXT_MENU_SUBTITLE_RGBA == Rgba::rgb(0x71, 0x71, 0x7A).to_word() as u64);
    assert!(CONTEXT_MENU_HOVER_BG_RGBA == Rgba::new(0, 0, 0, 0x0F).to_word() as u64);
    assert!(CONTEXT_MENU_DESTRUCTIVE_RGBA == Rgba::rgb(0xDC, 0x26, 0x26).to_word() as u64);
    assert!(CONTEXT_MENU_SEPARATOR_RGBA == Rgba::new(0, 0, 0, 0x14).to_word() as u64);
    assert!(CONTEXT_MENU_BACKDROP_RGBA == Rgba::new(0, 0, 0, 0x33).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_BACKDROP_RGBA == Rgba::new(0, 0, 0, 0x80).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_BG_RGBA == Rgba::rgb(0x23, 0x23, 0x26).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_BORDER_RGBA == Rgba::new(0xFF, 0xFF, 0xFF, 0x1F).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_TEXT_RGBA == Rgba::rgb(0xFA, 0xFA, 0xFA).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_SUBTITLE_RGBA == Rgba::rgb(0xA1, 0xA1, 0xAA).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_HOVER_BG_RGBA == Rgba::new(0xFF, 0xFF, 0xFF, 0x17).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA == Rgba::rgb(0xF8, 0x71, 0x71).to_word() as u64);
    assert!(CONTEXT_MENU_DARK_SEPARATOR_RGBA == Rgba::new(0xFF, 0xFF, 0xFF, 0x17).to_word() as u64);
};

/// Minimum menu surface width in logical px (`220.0`).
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

/// Single-line row height in logical px for a menu opened by touch (`44.0`).
#[inline]
pub const fn menu_touch_item_height() -> f32 {
    CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX as f32
}

/// Corner radius of a row highlight, concentric with the menu surface (`8.0`).
#[inline]
pub const fn menu_item_radius() -> f32 {
    (CONTEXT_MENU_CORNER_RADIUS_PX - CONTEXT_MENU_PADDING_Y_PX) as f32
}

/// Separator row height in logical px (`9.0`).
#[inline]
pub const fn menu_separator_height() -> f32 {
    CONTEXT_MENU_SEPARATOR_HEIGHT_PX as f32
}

/// Menu surface corner radius in logical px (`12.0`).
#[inline]
pub const fn menu_corner_radius() -> f32 {
    CONTEXT_MENU_CORNER_RADIUS_PX as f32
}

/// Inset between menu surface and rows in logical px (`4.0`).
#[inline]
pub const fn menu_padding_y() -> f32 {
    CONTEXT_MENU_PADDING_Y_PX as f32
}

/// Distance from menu surface edge to row content in logical px (`12.0`).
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

/// Color of the layer that dims the page under a touch menu.
#[inline]
pub const fn menu_backdrop_color(is_dark: bool) -> Rgba {
    Rgba(if is_dark { CONTEXT_MENU_DARK_BACKDROP_RGBA as u32 } else { CONTEXT_MENU_BACKDROP_RGBA as u32 })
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
