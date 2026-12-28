//! Composable [`EmptyState`] layout for empty lists, zero search results, and onboarding views.

use std::borrow::Cow;

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use crate::recipes::{
    EmptyStateRecipe, EmptyStateRecipeProps, EmptyStateSlots, merge_slot_and_class,
    try_use_recipe_theme,
};

/// Composable empty-state layout arranging an optional `icon`, `title`, optional `description`,
/// extra `children`, and primary/secondary action controls.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn EmptyState(
    title: TextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(optional, strip_option)] icon: Option<AnyView>,
    #[prop(optional, strip_option)] action: Option<AnyView>,
    #[prop(optional, strip_option)] secondary_action: Option<AnyView>,
    #[prop(default = false)] compact: Prop<bool>,
    #[prop(default = false)] bordered: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: EmptyStateSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let title_copy = title.into_copy();
    let desc_copy = description.into_copy();
    let compact_copy = compact.into_copy();
    let bordered_copy = bordered.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let EmptyStateSlots {
        root: slot_root,
        icon: slot_icon,
        title: slot_title,
        description: slot_description,
        actions: slot_actions,
    } = slots;

    let resolve_slots = move || {
        let props = EmptyStateRecipeProps {
            compact: compact_copy.get(),
            bordered: bordered_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_empty_state(&props)),
            None => EmptyStateRecipe.resolve_slots(&props),
        }
    };

    let icon_view = icon.map(|view| {
        Node::new()
            .data_slot("empty-state-icon")
            .aria(AriaProps::new().hidden(true))
            .class(move || resolve_slots().icon.merge(slot_icon.clone()))
            .child(view)
    });

    let title_view = Text(move || title_copy.get())
        .data_slot("empty-state-title")
        .aria(AriaProps::new().role(AriaRole::Heading))
        .class(move || resolve_slots().title.merge(slot_title.clone()));

    let desc_view = Show::new(
        move || desc_copy.get().is_some_and(|s| !s.is_empty()),
        move || {
            let slot_description = slot_description.clone();
            Text(move || desc_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("empty-state-description")
                .class(move || resolve_slots().description.merge(slot_description.clone()))
        },
    );

    let has_actions = action.is_some() || secondary_action.is_some();
    let actions_view = has_actions.then(|| {
        let mut row = Node::new()
            .data_slot("empty-state-actions")
            .class(move || resolve_slots().actions.merge(slot_actions.clone()));
        if let Some(primary) = action {
            row = row.child(primary);
        }
        if let Some(secondary) = secondary_action {
            row = row.child(secondary);
        }
        row
    });

    let body_extra = (!children.is_empty()).then_some(children);

    Node::new()
        .test_id(test_id)
        .data_slot("empty-state")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || {
                    a11y_copy.get().or_else(|| Some(title_copy.get()))
                }))),
        )
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style_copy)
        .child(icon_view)
        .child(title_view)
        .child(desc_view)
        .child(body_extra)
        .child(actions_view)
}
