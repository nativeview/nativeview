//! Reactive soft-keyboard inset hooks ([`use_keyboard_insets`], [`use_effective_bottom_inset`])
//! and [`KeyboardAvoidingView`] layout container built directly on `nativeview_dioxus::use_trait`.

use dioxus_core_macro::Props;
use nativeview_abi::EdgeInsets;
use nativeview_dioxus::prelude::*;
pub use nativeview_dioxus::{effective_bottom_inset, KeyboardInsetFlags, KeyboardInsets};

/// Subscribes strictly to the [`KeyboardInsets`] trait from the nearest [`TraitScope`] or
/// [`TraitProvider`] (zero re-renders on unrelated trait updates).
#[inline]
pub fn use_keyboard_insets() -> KeyboardInsets {
    use_trait::<KeyboardInsets>()
}

/// Computes the reactive effective bottom inset (in logical points/dp) from the active
/// [`SafeAreaInsets`] and [`KeyboardInsets`] traits using [`effective_bottom_inset`], reading the
/// host-reported [`KeyboardInsets::os_adjusts_resize`] flag automatically.
#[inline]
pub fn use_effective_bottom_inset() -> f32 {
    let safe_area = use_trait::<SafeAreaInsets>();
    let keyboard = use_keyboard_insets();
    effective_bottom_inset(safe_area.bottom, keyboard)
}

/// Flex column container that automatically applies bottom padding matching the effective soft
/// keyboard + safe-area inset so sticky bottom chrome (chat composers, forms, action bars) stays
/// cleanly above both the virtual keyboard and bottom home indicator with zero double-padding.
#[component]
pub fn KeyboardAvoidingView(
    #[props(default = true)] include_safe_area: bool,
    #[props(default)] extra_bottom_padding: f32,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let keyboard = use_keyboard_insets();
    let safe_bottom = if include_safe_area {
        use_trait::<SafeAreaInsets>().bottom
    } else {
        0.0
    };
    let extra = if extra_bottom_padding.is_finite() {
        extra_bottom_padding.max(0.0)
    } else {
        0.0
    };
    let bottom = effective_bottom_inset(safe_bottom, keyboard) + extra;

    let container_style = TypedStyle::new()
        .flex_col()
        .width_pct(100.0)
        .padding_insets(EdgeInsets {
            top: 0.0,
            right: 0.0,
            bottom,
            left: 0.0,
        })
        .merge_opt(nv_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            nv_style: container_style,
            {children}
        }
    }
}
