//! Accessible [`Breadcrumb`] navigation trail (`<nav aria-label="Breadcrumb">`,
//! `aria-current="page"`, hidden separator semantics, collision-free typed slot keys, reactive
//! row updates, and focus-restoring overflow collapse).

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_primitives::ScrollAffordance;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, AriaTriState, OverscrollBehavior, Scroll, ScrollAxes, Scrollbars,
};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Text,
    TextProp, View, WhenModifier, WhenTableModifier, component,
};

use crate::parts::{
    BreadcrumbEntry, BreadcrumbItem, FocusScrollController, InteractionProps,
    breadcrumb_visible_entries, is_activation_key, is_link_activation_key, link_value_modifier,
    use_instance_id,
};
use crate::recipes::{
    BreadcrumbRecipe, BreadcrumbRecipeProps, BreadcrumbSlots, merge_slot_and_class,
    try_use_recipe_theme,
};

/// Typed reconciliation key preventing user IDs (e.g. `"ellipsis"` or `"item-0"`) from colliding
/// with synthetic keys AND ensuring current-page vs link structure and separator presence stay
/// consistent across dynamic append/reorder mutations.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CrumbSlotKey {
    ExplicitId {
        id: String,
        is_current: bool,
        has_sep: bool,
    },
    Index {
        idx: usize,
        is_current: bool,
        has_sep: bool,
    },
    Ellipsis {
        has_sep: bool,
    },
}

impl CrumbSlotKey {
    fn node_id(&self, base_id: &str) -> String {
        match self {
            Self::ExplicitId { id, .. } => format!("{base_id}-id-{id}"),
            Self::Index { idx, .. } => format!("{base_id}-idx-{idx}"),
            Self::Ellipsis { .. } => format!("{base_id}-ellipsis"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RenderedCrumb {
    key: CrumbSlotKey,
    has_sep: bool,
    entry: BreadcrumbEntry,
    label: String,
    href: Option<String>,
    disabled: bool,
    is_current: bool,
}

fn crumb_node_id(base_id: &str, idx: usize, item: &BreadcrumbItem) -> String {
    match item.id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => format!("{base_id}-id-{id}"),
        None => format!("{base_id}-idx-{idx}"),
    }
}

/// Accessible breadcrumb trail (`role="navigation"`, `aria-label="Breadcrumb"`).
///
/// Marks the trailing crumb with `aria-current="page"`, hides decorative separators from
/// assistive technology (`aria-hidden="true"`, `role="presentation"`), renders non-actionable
/// items as plain text, and collapses intermediate entries behind an expandable `"…"` trigger
/// that restores real focus to the first enabled newly revealed crumb upon expansion.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Breadcrumb(
    items: Prop<Vec<BreadcrumbItem>>,
    #[prop(default = "/")] separator: TextProp,
    #[prop(default)] max_items: OptProp<usize>,
    #[prop(default = false)] scrollable: Prop<bool>,
    #[prop(default)] fading_edge_length: OptProp<f32>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<usize>>,
    #[prop(default = "Breadcrumb")] accessibility_label: TextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BreadcrumbSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let items_copy = items.into_copy();
    let sep_copy = separator.into_copy();
    let max_copy = max_items.into_copy();
    let scrollable_copy = scrollable.into_copy();
    let fade_copy = fading_edge_length.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-breadcrumb", tid_init.as_deref());
    let expanded = LocalSignal::new(false);
    let focus_ctrl = FocusScrollController::new_unwired();
    let recipe_theme = try_use_recipe_theme();
    let BreadcrumbSlots {
        root: slot_root,
        list: slot_list,
        item: slot_item,
        link: slot_link,
        current: slot_current,
        separator: slot_separator,
        ellipsis: slot_ellipsis,
    } = slots;

    let resolve_slots = move || {
        let props = BreadcrumbRecipeProps {
            scrollable: scrollable_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_breadcrumb(&props)),
            None => BreadcrumbRecipe.resolve_slots(&props),
        }
    };
    let resolved_fade = move || {
        let raw = fade_copy
            .get()
            .unwrap_or(if scrollable_copy.get() { 20.0 } else { 0.0 });
        if raw.is_finite() { raw.max(0.0) } else { 0.0 }
    };

    let entries = Prop::Derived(Box::new(move || {
        items_copy.with(|list| {
            let total = list.len();
            let visible = breadcrumb_visible_entries(total, max_copy.get(), expanded.get());
            visible
                .into_iter()
                .enumerate()
                .map(|(pos, entry)| {
                    let has_sep = pos > 0;
                    match entry {
                        BreadcrumbEntry::Item(idx) => {
                            let it = &list[idx];
                            let is_current = idx + 1 == total;
                            let key = match it.id.as_deref().filter(|s| !s.is_empty()) {
                                Some(id) => CrumbSlotKey::ExplicitId {
                                    id: id.to_owned(),
                                    is_current,
                                    has_sep,
                                },
                                None => CrumbSlotKey::Index {
                                    idx,
                                    is_current,
                                    has_sep,
                                },
                            };
                            RenderedCrumb {
                                key,
                                has_sep,
                                entry,
                                label: it.label.clone(),
                                href: it.href.clone(),
                                disabled: it.disabled,
                                is_current,
                            }
                        }
                        BreadcrumbEntry::Ellipsis(hidden) => RenderedCrumb {
                            key: CrumbSlotKey::Ellipsis { has_sep },
                            has_sep,
                            entry,
                            label: format!("Show {hidden} more breadcrumbs"),
                            href: None,
                            disabled: false,
                            is_current: false,
                        },
                    }
                })
                .collect::<Vec<RenderedCrumb>>()
        })
    }));

    let has_on_select = on_select.is_some();
    let rendered_items = For::new(
        entries,
        |c: &RenderedCrumb| c.key.clone(),
        move |sig: ReadSignal<RenderedCrumb>| {
            let initial = untrack(|| sig.get());
            let slot_item = slot_item.clone();
            let slot_link = slot_link.clone();
            let slot_current = slot_current.clone();
            let slot_separator = slot_separator.clone();
            let slot_ellipsis = slot_ellipsis.clone();
            let item_node_id = initial.key.node_id(&base_id);
            let base_id_expand = base_id.clone();

            let sep_view = initial.has_sep.then(|| {
                let slot_separator = slot_separator.clone();
                Text(move || sep_copy.get())
                    .data_slot("breadcrumb-separator")
                    .aria(AriaProps::new().hidden(true).role(AriaRole::Presentation))
                    .class(move || resolve_slots().separator.merge(slot_separator.clone()))
            });

            let body: AnyView = match initial.entry {
                BreadcrumbEntry::Ellipsis(_) => {
                    let expand_and_focus = move || {
                        let live_hidden = match untrack(|| sig.get().entry) {
                            BreadcrumbEntry::Ellipsis(n) => n,
                            BreadcrumbEntry::Item(_) => 0,
                        };
                        let target_id = untrack(|| {
                            items_copy.with(|list| {
                                let last = list.len().saturating_sub(1);
                                let end = (1 + live_hidden).min(last);
                                // Focus the first enabled newly revealed actionable crumb (or any
                                // first enabled actionable crumb if every newly revealed item is
                                // disabled/plain text).
                                (1..end)
                                    .chain(0..last)
                                    .find(|&idx| {
                                        let it = &list[idx];
                                        !it.disabled
                                            && (has_on_select
                                                || it
                                                    .href
                                                    .as_deref()
                                                    .is_some_and(|h| !h.is_empty()))
                                    })
                                    .map(|idx| crumb_node_id(&base_id_expand, idx, &list[idx]))
                            })
                        });
                        expanded.set(true);
                        if let Some(id) = target_id {
                            focus_ctrl.focus_and_scroll_id_awaiting(&id, false);
                        }
                    };
                    let expand_key = expand_and_focus.clone();
                    AnyView::new(
                        Node::new()
                            .debug_id(item_node_id.clone())
                            .test_id(item_node_id)
                            .data_slot("breadcrumb-ellipsis")
                            .aria(
                                AriaProps::new()
                                    .role(AriaRole::Button)
                                    .expanded(AriaTriState::False)
                                    .label(OptTextProp::Derived(Box::new(move || {
                                        Some(Cow::Owned(sig.get().label))
                                    }))),
                            )
                            .with(InteractionProps::new().focusable(true).tab_index(0i16))
                            .class(move || resolve_slots().ellipsis.merge(slot_ellipsis.clone()))
                            .on_press(move |_| expand_and_focus())
                            .on_key(InteractionEvent::KeyDown, move |cx| {
                                if is_activation_key(cx.event()) {
                                    cx.stop_propagation();
                                    expand_key();
                                }
                            })
                            .child(Text("…")),
                    )
                }
                BreadcrumbEntry::Item(_) if initial.is_current => AnyView::new(
                    Text(move || Cow::Owned(sig.get().label))
                        .debug_id(item_node_id.clone())
                        .test_id(item_node_id)
                        .data_slot("breadcrumb-current")
                        .aria(AriaProps::new().current(AriaCurrent::Page))
                        .class(move || resolve_slots().current.merge(slot_current.clone())),
                ),
                BreadcrumbEntry::Item(_) => {
                    let actionable = move || {
                        let c = sig.get();
                        !c.disabled
                            && (has_on_select || c.href.as_deref().is_some_and(|h| !h.is_empty()))
                    };
                    let mods = link_value_modifier(
                        Prop::Derived(Box::new(move || {
                            let c = sig.get();
                            if c.disabled {
                                String::new()
                            } else {
                                c.href.unwrap_or_default()
                            }
                        })),
                        Prop::Static(false),
                    );
                    let mut crumb_node = Node::new()
                        .debug_id(item_node_id.clone())
                        .test_id(item_node_id.clone())
                        .data_slot("breadcrumb-link")
                        .with(focus_ctrl.register_target(item_node_id))
                        .with(mods)
                        .with(
                            InteractionProps::new()
                                .disabled(move || sig.get().disabled)
                                .focusable(actionable)
                                .tab_index(move || Some(if actionable() { 0i16 } else { -1i16 })),
                        )
                        .aria(AriaProps::new().role(OptProp::Derived(Box::new(move || {
                            Some(if actionable() {
                                AriaRole::Link
                            } else {
                                AriaRole::Text
                            })
                        }))))
                        .class(move || {
                            if actionable() {
                                resolve_slots().link.merge(slot_link.clone())
                            } else {
                                resolve_slots().current.merge(slot_current.clone())
                            }
                        })
                        .child(Text(move || Cow::Owned(sig.get().label)));

                    if let Some(cb) = on_select {
                        crumb_node = crumb_node
                            .on_press(move |_| {
                                let c = untrack(|| sig.get());
                                if !c.disabled
                                    && let BreadcrumbEntry::Item(idx) = c.entry
                                {
                                    let _ = cb.try_call(idx);
                                }
                            })
                            .on_key(InteractionEvent::KeyDown, move |cx| {
                                if is_link_activation_key(cx.event()) {
                                    let c = untrack(|| sig.get());
                                    if !c.disabled
                                        && let BreadcrumbEntry::Item(idx) = c.entry
                                    {
                                        cx.prevent_default();
                                        cx.stop_propagation();
                                        let _ = cb.try_call(idx);
                                    }
                                }
                            });
                    }
                    AnyView::new(crumb_node)
                }
            };

            Node::new()
                .data_slot("breadcrumb-item")
                .aria(AriaProps::new().role(AriaRole::ListItem))
                .class(move || resolve_slots().item.merge(slot_item.clone()))
                .child(sep_view)
                .child(body)
        },
    );

    let list_node = Node::new()
        .data_slot("breadcrumb-list")
        .aria(AriaProps::new().role(AriaRole::List))
        .class(move || resolve_slots().list.merge(slot_list.clone()))
        .with(WhenTableModifier::<Scroll, _, _>::new(
            move || scrollable_copy.get(),
            move || {
                ScrollProps::new()
                    .axes(ScrollAxes::Horizontal)
                    .scrollbars(Scrollbars::Never)
                    .overscroll_behavior_x(OverscrollBehavior::Contain)
                    .fading_edge_length(Prop::Derived(Box::new(resolved_fade)))
                    .scroll_padding_right(Prop::Derived(Box::new(resolved_fade)))
                    .scroll_padding_left(Prop::Derived(Box::new(resolved_fade)))
            },
        ))
        .with(WhenModifier::new(
            move || scrollable_copy.get(),
            ScrollAffordance::horizontal,
        ))
        .child(rendered_items);
    focus_ctrl.attach_effect();

    Node::new()
        .test_id(test_id)
        .data_slot("breadcrumb")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(a11y_copy.get())
                }))),
        )
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style_copy)
        .child(list_node)
}
