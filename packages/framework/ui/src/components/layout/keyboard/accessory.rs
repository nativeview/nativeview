//! Keyboard accessory container ([`KeyboardAccessoryView`]) and visibility policy
//! ([`AccessoryVisibility`]) coordinating [`KeyboardAccessoryInset`] for wrapped scroll/form
//! subtrees without scroll hijacking.

use nativeview_abi::num::finite_non_neg_f32;
use nativeview_reactive::{
    create_child_scope, create_effect_in_scope, current_scope_id, in_scope,
    provide_context_in_scope, try_use_context, untrack, LocalSignal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{
    component, AnyView, ChildTarget, ModifierList, MountCx, Node, OptProp, OptTextProp, Prop, View,
};

use crate::components::interactive::InteractionProps;
use crate::components::layout::keyboard::avoiding::{
    use_keyboard_insets, KeyboardAccessoryInset, KeyboardInsets,
};
use crate::components::layout::keyboard::sticky::KeyboardStickyView;
use crate::focus::current_focused_id;

/// Controls when a [`KeyboardAccessoryView`]'s docked `accessory` bar is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessoryVisibility {
    /// Visible only while the on-screen soft keyboard is presented (`use_keyboard_insets().visible()`).
    #[default]
    WhenKeyboardVisible,
    /// Visible whenever a focusable control in the nearest [`crate::FocusScopeProvider`] holds
    /// focus (`current_focused_id().is_some()`) or the soft keyboard is visible. Works on desktop,
    /// hardware keyboards, and mobile touchscreens.
    WhenFocused,
    /// Always docked: rests on the bottom safe area when the keyboard is closed and lifts above
    /// the keyboard when open (chat composer pattern).
    Always,
}

/// Evaluates whether an accessory bar should be visible for the given mode, keyboard state, and
/// focus presence.
#[inline]
pub const fn is_accessory_visible(
    visibility: AccessoryVisibility,
    keyboard: KeyboardInsets,
    has_focus: bool,
) -> bool {
    match visibility {
        AccessoryVisibility::WhenKeyboardVisible => keyboard.visible(),
        AccessoryVisibility::WhenFocused => keyboard.visible() || has_focus,
        AccessoryVisibility::Always => true,
    }
}

/// Provides a scoped [`KeyboardAccessoryInset`] to `children` only (composing additively with any
/// enclosing [`KeyboardAccessoryInset`]) without leaking to sibling nodes such as the accessory bar.
struct AccessoryInsetScope<V> {
    height: Prop<f32>,
    children: V,
}

impl<V: View> View for AccessoryInsetScope<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(effect_scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let parent_inset = try_use_context::<KeyboardAccessoryInset>();
        let height_prop = self.height.into_copy();
        let compute = move || {
            let parent = parent_inset.map_or(0.0, KeyboardAccessoryInset::get);
            parent + finite_non_neg_f32(height_prop.get())
        };
        let initial = in_scope(effect_scope, || untrack(compute));
        let sig = LocalSignal::new_in_scope(effect_scope, initial);
        create_effect_in_scope(effect_scope, move || {
            let next = compute();
            if sig.with_untracked(|cur| *cur != next) {
                let _ = sig.try_set(next);
            }
        });
        let Some(child_scope) = create_child_scope(effect_scope) else {
            return;
        };
        provide_context_in_scope(child_scope, KeyboardAccessoryInset::new(sig));
        in_scope(child_scope, || {
            self.children.mount(cx, target);
        });
    }
}

/// Coordinates a bottom-docked keyboard accessory view (`accessory`) with wrapped `children`.
///
/// - Publishes [`KeyboardAccessoryInset`] to `children` equal to `accessory_height` when visible
///   and `0.0` when hidden so any wrapped [`crate::KeyboardAvoidingView`] or consumer of
///   [`crate::use_effective_bottom_inset`] clears both the keyboard and the accessory bar without
///   scroll hijacking.
/// - Renders `accessory` inside a bottom-anchored [`KeyboardStickyView`] with
///   `keep_focus_on_press(true)` so tapping controls inside the bar never blurs the active text
///   input.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardAccessoryView(
    /// When the accessory bar is visible.
    #[prop(default)]
    visibility: Prop<AccessoryVisibility>,
    /// Reserved height (in logical points/dp) published via [`KeyboardAccessoryInset`] when visible.
    #[prop(default = 44.0)]
    accessory_height: Prop<f32>,
    /// Accessory view (toolbar, suggestion bar, composer) docked above the keyboard.
    accessory: AnyView,
    /// Optional inline style overrides on the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers on the outer container.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Wrapped screen, scroll view, or input subtree.
    children: AnyView,
) -> impl View {
    let visibility = visibility.into_copy();
    let accessory_height = accessory_height.into_copy();
    let nv_style = nv_style.into_copy();

    let is_visible = move || {
        let mode = visibility.get();
        let keyboard = use_keyboard_insets();
        let has_focus = matches!(mode, AccessoryVisibility::WhenFocused)
            && current_focused_id().is_some();
        is_accessory_visible(mode, keyboard, has_focus)
    };

    let scoped_children = AccessoryInsetScope {
        height: Prop::Derived(Box::new(move || {
            if is_visible() {
                finite_non_neg_f32(accessory_height.get())
            } else {
                0.0
            }
        })),
        children,
    };

    let sticky_accessory = KeyboardStickyView::new()
        .enabled(Prop::Derived(Box::new(is_visible)))
        .with(
            ModifierList::new().with(InteractionProps::new().keep_focus_on_press(true)),
        )
        .nv_style(OptProp::Derived(Box::new(move || {
            let mut st = TypedStyle::new().z_index(10);
            if !is_visible() {
                st = st.display(Display::None);
            }
            Some(st)
        })))
        .children(accessory);

    Node::new()
        .test_id(test_id)
        .data_slot("keyboard-accessory-view")
        .with(with)
        .style(move || {
            TypedStyle::new()
                .position_relative()
                .flex_col()
                .width_pct(100.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(scoped_children)
        .child(sticky_accessory)
}
