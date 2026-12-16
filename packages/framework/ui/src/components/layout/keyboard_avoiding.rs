//! Reactive soft-keyboard inset hooks ([`use_keyboard_insets`], [`use_keyboard_accessory_inset`],
//! [`use_effective_bottom_inset`]), [`KeyboardAccessoryInset`] coordination context, and
//! [`KeyboardAvoidingView`] layout container built directly on `nativeview_interop::traits::use_trait`.

use nativeview_abi::EdgeInsets;
pub use nativeview_interop::traits::{
    effective_bottom_inset, KeyboardInsetFlags, KeyboardInsets, SafeAreaEdges, SafeAreaInsets,
};
use nativeview_interop::traits::use_trait;
use nativeview_reactive::{try_use_context, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_view::{
    component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TraitValueScope, View,
};

use crate::components::layout::safe_area::use_safe_area_insets;

/// Clamps non-finite or negative inset values to `0.0`.
#[inline]
pub(crate) fn sanitize_inset(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Reactive context carrying the vertical height (in logical points/dp) reserved at the bottom of
/// the viewport by an enclosing [`crate::KeyboardAccessoryView`].
///
/// Defaults to `0.0` when no [`crate::KeyboardAccessoryView`] is active in scope.
#[derive(Debug, Clone, Copy)]
pub struct KeyboardAccessoryInset {
    height: LocalSignal<f32>,
}

impl KeyboardAccessoryInset {
    /// Creates a new [`KeyboardAccessoryInset`] backed by a reactive [`LocalSignal`].
    #[inline]
    pub const fn new(height: LocalSignal<f32>) -> Self {
        Self { height }
    }

    /// Reads the current sanitized accessory height (`>= 0.0`, finite) reactively.
    #[inline]
    pub fn get(self) -> f32 {
        sanitize_inset(self.height.get())
    }

    /// Returns the underlying reactive signal.
    #[inline]
    pub const fn signal(self) -> LocalSignal<f32> {
        self.height
    }
}

/// Subscribes strictly to the [`KeyboardInsets`] trait from the nearest trait scope
/// (zero re-renders on unrelated trait updates).
#[inline]
pub fn use_keyboard_insets() -> KeyboardInsets {
    use_trait::<KeyboardInsets>()
}

/// Returns the reactive bottom inset (in logical points/dp) reserved by any enclosing
/// [`crate::KeyboardAccessoryView`], or `0.0` when no accessory is visible or mounted.
#[inline]
pub fn use_keyboard_accessory_inset() -> f32 {
    try_use_context::<KeyboardAccessoryInset>().map_or(0.0, KeyboardAccessoryInset::get)
}

/// Computes the reactive effective bottom inset (in logical points/dp) from the active
/// [`SafeAreaInsets`], [`KeyboardInsets`], and any enclosing [`KeyboardAccessoryInset`], reading
/// the host-reported [`KeyboardInsets::os_adjusts_resize`] flag automatically.
#[inline]
pub fn use_effective_bottom_inset() -> f32 {
    let safe_area = use_trait::<SafeAreaInsets>();
    let keyboard = use_keyboard_insets();
    effective_bottom_inset(safe_area.bottom, keyboard) + use_keyboard_accessory_inset()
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
            let extra = sanitize_inset(extra_bottom_padding.get());
            let accessory = use_keyboard_accessory_inset();
            let bottom = effective_bottom_inset(safe_bottom, keyboard) + accessory + extra;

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
