//! Shared interactive pseudo-state rule builders (`:hover`, `:active`, `:focus-visible`,
//! `:disabled`, typed [`CursorKind`]) and cross-platform monotonic millisecond clock.

use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::{CursorKind, StylePatchExt, TypedStyle};

use crate::components::roles::error_indicator;
use crate::theme::{composite, Theme};

/// Computes an opaque composited hover fill for opaque backgrounds or the translucent hover layer
/// for transparent backgrounds (so both Web `getComputedStyle` and Skia pixels visibly respond).
#[inline]
pub const fn hover_bg(theme: &Theme, base_bg: ColorRgba) -> ColorRgba {
    if base_bg.a == 0 {
        theme.state.hover
    } else {
        composite(theme.state.hover, base_bg)
    }
}

/// Computes an opaque composited active/pressed fill or translucent active layer.
#[inline]
pub const fn active_bg(theme: &Theme, base_bg: ColorRgba) -> ColorRgba {
    if base_bg.a == 0 {
        theme.state.active
    } else {
        composite(theme.state.active, base_bg)
    }
}

/// Attaches declarative `:hover`, `:active`, `:focus-visible`, `:disabled`, and `CursorKind` rules
/// to any pressable control (`Button`, `IconButton`, `Checkbox`, `Switch`, `TabTrigger`, triggers,
/// menu/list items, calendar cells, disclosure summary, dismiss buttons).
#[inline]
pub fn with_pressable_states(
    style: TypedStyle,
    theme: &Theme,
    base_bg: ColorRgba,
    disabled: bool,
) -> TypedStyle {
    let hover = hover_bg(theme, base_bg);
    let active = active_bg(theme, base_bg);
    let focus_border = theme.border.focus;
    style
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Pointer
        })
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(active))
        .on_focus_visible_with(|p| p.border(2.0, focus_border))
        .on_disabled_with(|p| p.opacity(0.5).cursor(CursorKind::NotAllowed))
}

/// Attaches subtle declarative `:hover`, `:active`, `:focus-visible`, and `CursorKind::Pointer`
/// rules to navigation links, sidebar items, ToC entries, and inline links.
#[inline]
pub fn with_subtle_nav_states(style: TypedStyle, theme: &Theme, active: bool) -> TypedStyle {
    let base_bg = if active {
        theme.status.accent.subtle
    } else {
        ColorRgba::TRANSPARENT
    };
    let hover = hover_bg(theme, base_bg);
    let pressed = active_bg(theme, base_bg);
    let focus_border = theme.border.focus;
    style
        .cursor(CursorKind::Pointer)
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(pressed))
        .on_focus_visible_with(|p| p.border(2.0, focus_border))
}

/// Attaches declarative `:hover`, `:focus`, `:focus-visible`, `:disabled`, and `CursorKind::Text`
/// rules to text-input controls (`Input`, `Combobox` input).
#[inline]
pub fn with_input_states(
    style: TypedStyle,
    theme: &Theme,
    base_bg: ColorRgba,
    has_error: bool,
    disabled: bool,
) -> TypedStyle {
    let focus_border = if has_error {
        error_indicator(theme)
    } else {
        theme.border.focus
    };
    let hover = hover_bg(theme, base_bg);
    style
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Text
        })
        .on_hover_with(|p| p.bg(hover).border_color(focus_border))
        .on_focus_with(|p| p.border(2.0, focus_border))
        .on_focus_visible_with(|p| p.border(2.0, focus_border))
        .on_disabled_with(|p| p.opacity(0.55).cursor(CursorKind::NotAllowed))
}

/// Returns `explicit` when provided and non-empty, or a deterministic per-component-instance ID
/// scoped by Dioxus's `ScopeId` (`"{prefix}-s{id}"`) so multiple unnamed instances never collide
/// on DOM `id`, `anchor-name`, or ARIA IDREFs across SSR and client hydration.
#[inline]
pub(crate) fn use_instance_id(prefix: &str, explicit: Option<&str>) -> String {
    let scope_idx = dioxus_core::use_hook(|| dioxus_core::current_scope_id().0);
    match explicit {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => format!("{prefix}-s{scope_idx}"),
    }
}

/// Monotonic timestamp in milliseconds, safe on both native targets and `wasm32-unknown-unknown`.
#[cfg(feature = "overlays")]
pub(crate) fn monotonic_now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static EPOCH: OnceLock<Instant> = OnceLock::new();
        EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}
