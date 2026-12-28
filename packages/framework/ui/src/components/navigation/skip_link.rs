//! Accessible [`SkipLink`] that stays visually hidden until keyboard-focused, then moves real
//! focus and scrolls to the target landmark (`#main-content` by default) with RTL-aware placement.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_style::{PlatformKind, SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, Overflow};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View, component,
};

use crate::parts::{
    HAS_LINKING_FEATURE, InteractionProps, is_link_activation_key, link_value_modifier,
    normalize_skip_target, use_focus_and_scroll_controller, use_is_rtl,
};
use crate::recipes::{
    SkipLinkRecipe, SkipLinkRecipeProps, SkipLinkSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};

/// Accessible keyboard skip-navigation link (`role="link"`, `href="#<target_id>"`).
///
/// Visually clipped off-screen (`1×1px`, `opacity: 0`) while unfocused while remaining in the
/// keyboard Tab order (`tabindex="0"`). When focused via `Tab`, it reveals cleanly at the logical
/// leading edge (top-left in LTR, top-right in RTL). On Web with `linking` enabled and no custom
/// `on_activate` callback, native browser `#target` fragment navigation runs unintercepted; on all
/// other hosts (and whenever `linking` is unavailable or `on_activate` is set), activating jumps
/// focus and scrolls the target landmark into view through [`use_focus_and_scroll_controller`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SkipLink(
    #[prop(default = "main-content")] target_id: TextProp,
    #[prop(default = "Skip to main content")] label: TextProp,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional, strip_option, into)] on_activate: Option<Callback<String>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SkipLinkSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let target_copy = target_id.into_copy();
    let label_copy = label.into_copy();
    let direction_copy = direction.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let focused = LocalSignal::new(false);
    let focus_ctrl = use_focus_and_scroll_controller();
    let recipe_theme = try_use_recipe_theme();
    let SkipLinkSlots { root: slot_root } = slots;

    let resolve_slots = move || {
        let props = SkipLinkRecipeProps {
            focused: focused.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_skip_link(&props)),
            None => SkipLinkRecipe.resolve_slots(&props),
        }
    };

    let activate = move || {
        let raw = untrack(|| target_copy.get());
        let clean = normalize_skip_target(raw.as_ref()).to_owned();
        if !clean.is_empty() {
            focus_ctrl.focus_and_scroll_id(&clean, true);
            if let Some(cb) = on_activate {
                let _ = cb.try_call(clean);
            }
        }
    };

    let mut mods = link_value_modifier(
        Prop::Derived(Box::new(move || {
            let raw = target_copy.get();
            let clean = normalize_skip_target(raw.as_ref());
            if clean.is_empty() {
                String::new()
            } else {
                format!("#{clean}")
            }
        })),
        Prop::Static(false),
    );
    mods.extend_list(with);

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot("skip-link")
        .with(mods)
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(label_copy.get())
                }))),
        )
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let theme = use_theme();
            let is_rtl = use_is_rtl(direction_copy.get());
            let base = if focused.get() {
                let pos = TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(theme.spacing.sm)
                    .z_index(Layer::Popover.z())
                    .opacity(1.0);
                if is_rtl {
                    pos.inset_right_px(theme.spacing.sm)
                } else {
                    pos.inset_left_px(theme.spacing.sm)
                }
            } else {
                let hidden = TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .width_px(1.0)
                    .height_px(1.0)
                    .padding(0.0)
                    .border_width(0.0)
                    .overflow(Overflow::Hidden)
                    .opacity(0.0)
                    .pointer_events_none()
                    .z_index(Layer::Popover.z());
                if is_rtl {
                    hidden.inset_right_px(0.0)
                } else {
                    hidden.inset_left_px(0.0)
                }
            };
            base.merge_opt(nv_style_copy.get().as_ref())
        })
        .on_focus(move |_| focused.set(true))
        .on_blur(move |_| focused.set(false))
        .child(Text(move || {
            let s = label_copy.get();
            if s.is_empty() {
                Cow::Borrowed("Skip to main content")
            } else {
                s
            }
        }));

    // Defer to native `<a href="#target">` on Web only when `linking` actually emits the anchor
    // AND no custom `on_activate` owns activation; otherwise always drive focus + scroll here.
    let use_native_web_anchor =
        PlatformKind::runtime().is_web() && HAS_LINKING_FEATURE && on_activate.is_none();
    if !use_native_web_anchor {
        let activate_key = activate;
        node = node
            .on_press(move |_| activate())
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_link_activation_key(cx.event()) {
                    cx.prevent_default();
                    cx.stop_propagation();
                    activate_key();
                }
            });
    }

    node
}
