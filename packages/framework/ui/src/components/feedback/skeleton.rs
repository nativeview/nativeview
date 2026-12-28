//! Accessible reduced-motion-safe [`Skeleton`] loading placeholder with `Rect`, `Text`
//! (multi-line rhythm), and `Circle` variants.

use std::borrow::Cow;

use nativeview_reactive::ReadSignal;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Overflow};
use nativeview_view::{
    AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View, component,
};

use crate::parts::{ReducedMotion, SkeletonVariant, use_trait};
use crate::recipes::{
    SkeletonRecipe, SkeletonRecipeProps, SkeletonSlots, merge_slot_and_class, try_use_recipe_theme,
};

/// Reduced-motion-safe loading placeholder supporting `Rect`, `Text` (with natural multi-line
/// trailing short bar), and `Circle` variants.
///
/// Decorative by default (`aria-hidden="true"`). Provide `accessibility_label` when the skeleton
/// represents a loading region: the placeholder container sets `aria-busy="true"` while a sibling
/// visually-hidden live status region announces the label cleanly without being suppressed by
/// `aria-busy`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Skeleton(
    #[prop(default)] variant: Prop<SkeletonVariant>,
    #[prop(default = 1usize)] lines: Prop<usize>,
    #[prop(default = true)] animated: Prop<bool>,
    #[prop(default)] width: OptProp<f32>,
    #[prop(default)] height: OptProp<f32>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SkeletonSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let variant_copy = variant.into_copy();
    let lines_copy = lines.into_copy();
    let animated_copy = animated.into_copy();
    let width_copy = width.into_copy();
    let height_copy = height.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SkeletonSlots {
        root: slot_root,
        line: slot_line,
    } = slots;

    let resolve_slots = move || {
        let reduced = use_trait::<ReducedMotion>();
        let props = SkeletonRecipeProps {
            variant: variant_copy.get(),
            animated: animated_copy.get() && !reduced,
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_skeleton(&props)),
            None => SkeletonRecipe.resolve_slots(&props),
        }
    };

    let line_indices = Prop::Derived(Box::new(move || {
        let count = match variant_copy.get() {
            SkeletonVariant::Text => lines_copy.get().clamp(1, 24),
            SkeletonVariant::Rect | SkeletonVariant::Circle => 1,
        };
        (0..count).collect::<Vec<usize>>()
    }));

    let has_label = move || a11y_copy.get().is_some_and(|s| !s.trim().is_empty());

    let bars = For::new(
        line_indices,
        |&idx| idx,
        move |idx_sig: ReadSignal<usize>| {
            let slot_line = slot_line.clone();
            Node::new()
                .data_slot("skeleton-line")
                .aria(AriaProps::new().hidden(true))
                .class(move || resolve_slots().line.merge(slot_line.clone()))
                .style(move || {
                    let idx = idx_sig.get();
                    let kind = variant_copy.get();
                    let total = match kind {
                        SkeletonVariant::Text => lines_copy.get().clamp(1, 24),
                        SkeletonVariant::Rect | SkeletonVariant::Circle => 1,
                    };
                    let mut st = TypedStyle::new();
                    let w_opt = width_copy.get().filter(|v| v.is_finite() && *v > 0.0);
                    let h_opt = height_copy.get().filter(|v| v.is_finite() && *v > 0.0);
                    if let Some(w) = w_opt {
                        st = st.min_width_px(w).width_px(w);
                        if kind == SkeletonVariant::Circle && h_opt.is_none() {
                            st = st.min_height_px(w);
                        }
                    } else if kind == SkeletonVariant::Text && total > 1 && idx + 1 == total {
                        // Trailing text line sits at 75% width for realistic paragraph rhythm.
                        st = st.width_pct(75.0);
                    }
                    if let Some(h) = h_opt {
                        st = st.min_height_px(h);
                        if kind == SkeletonVariant::Circle && w_opt.is_none() {
                            st = st.min_width_px(h).width_px(h);
                        }
                    }
                    st
                })
        },
    );

    let status_announcement = Show::new(has_label, move || {
        Node::new()
            .data_slot("skeleton-status")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Status)
                    .live(AriaLive::Polite),
            )
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .width_px(1.0)
                    .height_px(1.0)
                    .opacity(0.0)
                    .overflow(Overflow::Hidden)
                    .pointer_events_none(),
            )
            .child(Text(move || a11y_copy.get().unwrap_or(Cow::Borrowed(""))))
    });

    let placeholder_box = Node::new()
        .data_slot("skeleton-region")
        .aria(
            AriaProps::new()
                .hidden(move || !has_label())
                .busy(has_label)
                .label(OptTextProp::Derived(Box::new(move || {
                    a11y_copy.get().filter(|s| !s.trim().is_empty())
                }))),
        )
        .class(move || resolve_slots().root)
        .child(bars);

    Node::new()
        .test_id(test_id)
        .data_slot("skeleton")
        .with(with)
        .aria(AriaProps::new().hidden(move || !has_label()))
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style_copy)
        .child(placeholder_box)
        .child(status_announcement)
}
