//! Minimal composable primitive ([`KeyboardStickyView`]) that anchors arbitrary children to the
//! bottom of its container and lifts them above the soft keyboard and bottom safe area.

use nativeview_style::TypedStyle;
use nativeview_view::{
    component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TraitValueScope, View,
};

use crate::components::layout::keyboard::avoiding::{
    effective_bottom_inset, use_keyboard_insets, KeyboardInsets,
};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};

/// Computes the bottom lift offset (in logical points/dp) for [`KeyboardStickyView`].
///
/// - When `enabled` is `false`, returns `0.0`.
/// - Otherwise adds [`effective_bottom_inset`] to `offset_opened` while `keyboard.visible()` is
///   `true` or `offset_closed` when hidden, clamping negative totals to `0.0`.
#[inline]
pub fn keyboard_sticky_bottom_offset(
    safe_area_bottom: f32,
    keyboard: KeyboardInsets,
    offset_closed: f32,
    offset_opened: f32,
    enabled: bool,
) -> f32 {
    if !enabled {
        return 0.0;
    }
    let base = effective_bottom_inset(safe_area_bottom, keyboard);
    let extra_raw = if keyboard.visible() {
        offset_opened
    } else {
        offset_closed
    };
    let extra = if extra_raw.is_finite() {
        extra_raw
    } else {
        0.0
    };
    (base + extra).max(0.0)
}

/// Bottom-anchored container that lifts arbitrary `children` cleanly above the soft keyboard and
/// bottom safe area, consuming [`SafeAreaEdges::BOTTOM`] for its descendants.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardStickyView(
    /// Additional vertical offset (in logical points/dp) applied while the keyboard is hidden.
    #[prop(default = 0.0)]
    offset_closed: Prop<f32>,
    /// Additional vertical offset (in logical points/dp) applied while the keyboard is visible.
    #[prop(default = 0.0)]
    offset_opened: Prop<f32>,
    /// Whether to include the bottom safe-area inset and consume [`SafeAreaEdges::BOTTOM`].
    #[prop(default = true)]
    include_safe_area: Prop<bool>,
    /// When `false`, disables lifting (`bottom: 0`) and leaves bottom safe-area insets unconsumed.
    #[prop(default = true)]
    enabled: Prop<bool>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Content lifted above the keyboard.
    children: AnyView,
) -> impl View {
    let offset_closed = offset_closed.into_copy();
    let offset_opened = offset_opened.into_copy();
    let include_safe_area = include_safe_area.into_copy();
    let enabled = enabled.into_copy();
    let nv_style = nv_style.into_copy();

    let scoped_children = TraitValueScope::<SafeAreaInsets, _>::new(
        move || {
            let current = use_safe_area_insets();
            if include_safe_area.get() && enabled.get() {
                current.consuming(SafeAreaEdges::BOTTOM)
            } else {
                current
            }
        },
        children,
    );

    Node::new()
        .test_id(test_id)
        .data_slot("keyboard-sticky-view")
        .with(with)
        .style(move || {
            let keyboard = use_keyboard_insets();
            let safe_bottom = if include_safe_area.get() {
                use_safe_area_insets().bottom
            } else {
                0.0
            };
            let bottom = keyboard_sticky_bottom_offset(
                safe_bottom,
                keyboard,
                offset_closed.get(),
                offset_opened.get(),
                enabled.get(),
            );
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(bottom)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(scoped_children)
}
