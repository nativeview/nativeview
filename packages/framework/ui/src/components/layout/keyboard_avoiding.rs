//! Reactive soft-keyboard inset hooks ([`use_keyboard_insets`], [`use_effective_bottom_inset`])
//! and [`KeyboardAvoidingView`] layout container built directly on `nativeview_interop::traits::use_trait`.

use nativeview_abi::EdgeInsets;
pub use nativeview_interop::traits::{
    effective_bottom_inset, KeyboardInsetFlags, KeyboardInsets, SafeAreaEdges, SafeAreaInsets,
};
use nativeview_interop::traits::use_trait;
use nativeview_style::TypedStyle;
use nativeview_view::{
    component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TraitValueScope, View,
};

use crate::components::layout::safe_area::use_safe_area_insets;

/// Subscribes strictly to the [`KeyboardInsets`] trait from the nearest trait scope
/// (zero re-renders on unrelated trait updates).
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
    #[prop(default = true)] include_safe_area: Prop<bool>,
    #[prop(default = 0.0)] extra_bottom_padding: Prop<f32>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let include_safe_area = include_safe_area.into_copy();
    let extra_bottom_padding = extra_bottom_padding.into_copy();
    let nv_style = nv_style.into_copy();

    let scoped_children = TraitValueScope::<SafeAreaInsets, _>::new(
        move || {
            let current = use_safe_area_insets();
            if include_safe_area.get() {
                current.consuming(SafeAreaEdges::BOTTOM)
            } else {
                current
            }
        },
        children,
    );

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let keyboard = use_keyboard_insets();
            let safe_bottom = if include_safe_area.get() {
                use_safe_area_insets().bottom
            } else {
                0.0
            };
            let extra_raw = extra_bottom_padding.get();
            let extra = if extra_raw.is_finite() {
                extra_raw.max(0.0)
            } else {
                0.0
            };
            let bottom = effective_bottom_inset(safe_bottom, keyboard) + extra;

            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .merge_opt(nv_style.get().as_ref())
                .add_padding_insets(EdgeInsets {
                    top: 0.0,
                    right: 0.0,
                    bottom,
                    left: 0.0,
                })
        })
        .child(scoped_children)
}
