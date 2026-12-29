//! Content panel ([`TabPanel`]) paired with a [`super::TabTrigger`].

use nativeview_reactive::untrack;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Scroll};
use nativeview_view::{
    AriaProps, ChildrenFn, Node, OptProp, OptTextProp, Prop, Show, View, component, table_effect,
};

use crate::components::layout::tabs::resolve_tabs_slots;
use crate::components::interactive::InteractionProps;
use crate::focus::Orientation;
use crate::parts::TabsContext;
use crate::recipes::{TabsRecipeProps, merge_slot_and_class, try_use_recipe_theme};

/// Content panel paired with a [`super::TabTrigger`] (`accessibilityRole="tabpanel"`, `aria-labelledby`).
#[component]
pub fn TabPanel(
    #[prop(into)] value: String,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = TabsContext::try_use();
    let labelled_by = ctx
        .as_ref()
        .map(|c| c.tab_id(&value))
        .unwrap_or_else(|| format!("tabs-tab-{value}"));
    let canonical_panel_id = ctx
        .as_ref()
        .map(|c| c.panel_id(&value))
        .unwrap_or_else(|| format!("tabs-panel-{value}"));
    let panel_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| canonical_panel_id.clone());
    let is_vertical = ctx
        .as_ref()
        .is_some_and(|c| c.orientation() == Orientation::Vertical);
    let slot_panel = ctx
        .as_ref()
        .map(|c| c.slots().panel.clone())
        .unwrap_or_default();
    let (class, nv_style, recipe_theme) = (
        class.into_copy(),
        nv_style.into_copy(),
        try_use_recipe_theme(),
    );
    let (ctx_scroll, panel_val) = (ctx.clone(), value.clone());
    let is_active = Prop::Derived(Box::new(move || {
        ctx.as_ref().is_some_and(|c| c.active().get() == value)
    }));

    Show::new(is_active, move || {
        let (children, sp) = (children.clone(), slot_panel.clone());
        let mut node = Node::new()
            .debug_id(canonical_panel_id.clone())
            .test_id(panel_id.clone())
            .data_slot("tabs-panel")
            .aria(
                AriaProps::new()
                    .role(AriaRole::TabPanel)
                    .labelled_by(labelled_by.clone()),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .class(move || {
                let props = TabsRecipeProps {
                    selected: true,
                    disabled: false,
                    vertical: is_vertical,
                    glass: false,
                    floating_pill: false,
                    scrollable: false,
                };
                let resolved = resolve_tabs_slots(recipe_theme, &props);
                merge_slot_and_class(resolved.panel, sp.clone(), class.get())
            })
            .style_opt(OptProp::Derived(Box::new(move || nv_style.get())));
        if let Some(c) = ctx_scroll.clone() {
            let pv = panel_val.clone();
            let mount_seq = untrack(|| c.reselect_seq().get());
            node = node.with(table_effect(
                move || (c.reselect_seq().get(), c.reselect_value().get()),
                move |tx, id, (seq, rval)| {
                    if *seq > 0 && *seq != mount_seq && rval.as_deref() == Some(pv.as_str()) {
                        tx.edit::<Scroll>(id)
                            .requested_scroll_y(Some(0.0))
                            .requested_scroll_seq(*seq);
                    }
                },
            ));
        }
        node.child(children.call())
    })
}
