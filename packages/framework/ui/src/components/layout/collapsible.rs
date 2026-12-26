//! Feature-independent accessible [`Collapsible`] container supporting arbitrary custom trigger
//! views, controlled or uncontrolled state, lazy or mounted panel content, and keyboard
//! (`Enter` / `Space`) toggling.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{untrack, Callback};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, Overflow};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, Text, View,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{use_instance_id, InteractionProps};
pub use crate::parts::CollapsibleTriggerPlacement;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, CollapsibleRecipe, CollapsibleRecipeProps,
    CollapsibleSlots,
};

/// Accessible collapsible section with an arbitrary `trigger` view and expandable `children`
/// content (`aria-expanded`, `aria-controls`, `role="region"`).
///
/// Unlike `Disclosure` (which targets native `<details>`/`<summary>` with plain text
/// summaries and requires the `motion` feature), `Collapsible` works unconditionally across every
/// platform and accepts any custom header/trigger view.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Collapsible(
    trigger: AnyView,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default = true)] show_chevron: Prop<bool>,
    #[prop(default)] trigger_placement: CollapsibleTriggerPlacement,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: CollapsibleSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_ctrl = use_controlled_signal(open, default_open, on_open_change);
    let disabled_copy = disabled.into_copy();
    let show_chevron_copy = show_chevron.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let CollapsibleSlots {
        root: slot_root,
        trigger: slot_trigger,
        trigger_inner: slot_trigger_inner,
        chevron: slot_chevron,
        content: slot_content,
    } = slots;
    let resolve_col = move || {
        let props = CollapsibleRecipeProps {
            disabled: disabled_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_collapsible(&props)),
            None => CollapsibleRecipe.resolve_slots(&props),
        }
    };

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-collapsible", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let toggle = Callback::new(move |()| {
        if untrack(|| disabled_copy.get()) {
            return;
        }
        let next = !untrack(|| open_ctrl.get());
        open_ctrl.set(next);
    });

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let content_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || open_ctrl.get())),
        move || {
            let children = children.clone();
            let cid = content_id_panel.clone();
            let tid = trigger_id_panel.clone();
            let sc = slot_content.clone();
            Node::new()
                .debug_id(cid.clone())
                .test_id(cid)
                .data_slot("collapsible-content")
                .aria(AriaProps::new().role(AriaRole::Region).labelled_by(tid))
                .class(move || resolve_col().content.merge(sc.clone()))
                .style(move || {
                    if open_ctrl.get() {
                        TypedStyle::new()
                    } else {
                        TypedStyle::new()
                            .display(Display::None)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(children.call())
        },
    );

    let data_mod = crate::parts::html_data_attrs_mod(move || {
        vec![(
            "state".to_owned(),
            if open_ctrl.get() { "open" } else { "closed" }.to_owned(),
        )]
    });

    let mut header = Node::new()
        .debug_id(trigger_id.clone())
        .test_id(trigger_id)
        .data_slot("collapsible-trigger")
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(accessibility_label)
                .expanded(move || {
                    Some(if open_ctrl.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })
                .controls(content_id),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(move || !disabled_copy.get())
                .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
        )
        .class(move || resolve_col().trigger.merge(slot_trigger.clone()))
        .on_press(move |_| {
            let _ = toggle.try_call(());
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                let _ = toggle.try_call(());
            }
        })
        .child(
            Node::new()
                .data_slot("collapsible-trigger-inner")
                .class(move || {
                    resolve_col()
                        .trigger_inner
                        .merge(slot_trigger_inner.clone())
                })
                .child(trigger),
        );

    let chevron_view = Show::new(show_chevron_copy, move || {
        let sch = slot_chevron.clone();
        Text(move || if open_ctrl.get() { "▾" } else { "▸" })
            .data_slot("collapsible-chevron")
            .class(move || resolve_col().chevron.merge(sch.clone()))
    });
    header = header.child(chevron_view);

    let root = Node::new()
        .test_id(base_id)
        .data_slot("collapsible")
        .with(data_mod)
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_col().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()));

    match trigger_placement {
        CollapsibleTriggerPlacement::Start => root.child(header).child(content_view),
        CollapsibleTriggerPlacement::End => root.child(content_view).child(header),
    }
}
