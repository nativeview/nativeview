//! Universal headless choice/selection primitive (`choice_group::{Root, MultiRoot, List, Item}`).
//!
//! Provides a single shared factorization for radio groups, tab lists, segmented controls, and
//! single/multi-select toggle pill strips:
//! - Controlled & uncontrolled single-select ([`Root`]) and multi-select ([`MultiRoot`]) state.
//! - WAI-ARIA role/state projection via [`ChoiceRole`] (`RadioGroup`, `TabList`, `ToggleGroup`).
//! - Roving `tabIndex` (`0` / `-1`) with `Interaction::roving_focus_group(true)` so keyboard arrow,
//!   `Home`, and `End` navigation transfers real focus and scrolls off-screen items into view.
//! - RTL-aware horizontal navigation, disabled skipping, optional wrapping, IME/modifier guards,
//!   and automatic vs manual activation ([`ChoiceActivation`]).

mod context;
mod nav;
#[cfg(all(test, feature = "button"))]
mod tests;

pub use context::{
    ChoiceGroupConfig, ChoiceGroupContext, ChoiceItemContext, use_choice_group,
    use_choice_item_selected, use_choice_item_value,
};
pub use nav::{
    ChoiceActivation, ChoiceRole, ChoiceSelectionMode, activate_single_value, choice_nav_index,
    choice_nav_index_any_axis, choice_tab_stop, collect_live_choice_items, first_enabled_index,
    last_enabled_index, step_enabled_index, toggle_choice_value,
};

#[cfg(feature = "button")]
use std::borrow::Cow;
#[cfg(feature = "button")]
use std::rc::Rc;

#[cfg(feature = "button")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "button")]
use nativeview_reactive::{Callback, CopyProp, on_cleanup, untrack};
#[cfg(feature = "button")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "button")]
use nativeview_tables::LayoutDirection;
#[cfg(feature = "button")]
use nativeview_tables::tables::{AriaOrientation, AriaTriState, Interaction};
#[cfg(feature = "button")]
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop,
    TypedEventModifier, View, WhenModifier, component, table_effect, table_fn,
    use_controlled_signal, use_node_ref,
};

#[cfg(feature = "button")]
use crate::focus::Orientation;
#[cfg(feature = "button")]
use crate::pressable::{PressActivationKeys, Pressable, matches_activation_keys};

#[cfg(feature = "button")]
fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
    }
}

#[cfg(feature = "button")]
fn aria_orientation(orientation: Orientation) -> AriaOrientation {
    match orientation {
        Orientation::Horizontal => AriaOrientation::Horizontal,
        Orientation::Vertical => AriaOrientation::Vertical,
    }
}

#[cfg(feature = "button")]
#[allow(clippy::too_many_arguments)]
fn build_group_container(
    node_ref: NodeRef,
    role: ChoiceRole,
    orientation: CopyProp<Orientation>,
    disabled: CopyProp<bool>,
    id: OptTextProp,
    test_id: OptTextProp,
    accessibility_label: OptTextProp,
    data_slot: OptTextProp,
    default_slot: &'static str,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(table_effect(
        Prop::Derived(Box::new(move || disabled.get())),
        |tx, node, &dis| {
            tx.edit::<Interaction>(node)
                .disabled(dis)
                .roving_focus_group(true);
        },
    )));
    mods.extend_list(with);

    let mut node = Node::new()
        .node_ref(node_ref)
        .debug_id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, default_slot))
        .aria(
            AriaProps::new()
                .role(role.container_role())
                .orientation(move || Some(aria_orientation(orientation.get())))
                .label(accessibility_label),
        )
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

#[cfg(feature = "button")]
#[allow(clippy::too_many_arguments)]
fn mount_choice_root(
    role: ChoiceRole,
    orientation: Prop<Orientation>,
    direction: OptProp<LayoutDirection>,
    activation: ChoiceActivation,
    loop_navigation: bool,
    disabled: Prop<bool>,
    id: OptTextProp,
    accessibility_label: OptTextProp,
    test_id: OptTextProp,
    data_slot: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: AnyView,
    provide: impl FnOnce(ChoiceGroupConfig),
) -> impl View {
    let orient_copy = orientation.into_copy();
    let dir_copy = direction.into_copy();
    let dis_copy = disabled.into_copy();
    let root_node = use_node_ref();
    provide(ChoiceGroupConfig {
        role,
        orientation: orient_copy,
        direction: dir_copy,
        activation,
        loop_navigation,
        disabled: dis_copy,
        root_node,
    });
    build_group_container(
        root_node,
        role,
        orient_copy,
        dis_copy,
        id,
        test_id,
        accessibility_label,
        data_slot,
        "choice-group-root",
        class,
        nv_style,
        with,
        children,
    )
}

/// Single-select headless choice group container (`choice_group::Root`).
///
/// Manages controlled or uncontrolled single selection, roving `tabIndex`, keyboard navigation,
/// and WAI-ARIA role/state projection for descendant [`Item`]s.
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default = true)] required: bool,
    #[prop(default = ChoiceRole::RadioGroup)] role: ChoiceRole,
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = ChoiceActivation::Automatic)] activation: ChoiceActivation,
    #[prop(default = true)] loop_navigation: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let sig = use_controlled_signal(value, default_value, on_value_change);
    mount_choice_root(
        role,
        orientation,
        direction,
        activation,
        loop_navigation,
        disabled,
        id,
        accessibility_label,
        test_id,
        data_slot,
        class,
        nv_style,
        with,
        children,
        move |cfg| {
            let _ = ChoiceGroupContext::provide_single(sig, required, cfg);
        },
    )
}

/// Multi-select headless choice group container (`choice_group::MultiRoot`).
///
/// Manages controlled or uncontrolled multi-selection (`Vec<String>`), defaulting to
/// [`ChoiceRole::ToggleGroup`] (`role="group"` / `role="button"` + `aria-pressed`) and
/// [`ChoiceActivation::Manual`] (arrow keys rove focus; `Enter`/`Space` toggles membership).
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MultiRoot(
    #[prop(default)] values: OptProp<Vec<String>>,
    #[prop(default)] default_values: Vec<String>,
    #[prop(optional, strip_option, into)] on_values_change: Option<Callback<Vec<String>>>,
    #[prop(default = ChoiceRole::ToggleGroup)] role: ChoiceRole,
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = ChoiceActivation::Manual)] activation: ChoiceActivation,
    #[prop(default = true)] loop_navigation: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let sig = use_controlled_signal(values, default_values, on_values_change);
    mount_choice_root(
        role,
        orientation,
        direction,
        activation,
        loop_navigation,
        disabled,
        id,
        accessibility_label,
        test_id,
        data_slot,
        class,
        nv_style,
        with,
        children,
        move |cfg| {
            let _ = ChoiceGroupContext::provide_multiple(sig, cfg);
        },
    )
}

/// Optional roving list container inside a split root/list primitive (such as `tabs::List`).
///
/// Emits the enclosing [`ChoiceGroupContext`]'s container ARIA role, `aria-orientation`, and
/// `Interaction::roving_focus_group(true)`, and binds `list_node` for scoped tree traversal.
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn List(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = ChoiceGroupContext::try_use();
    let role = ctx.as_ref().map_or(ChoiceRole::TabList, |c| c.role());
    let list_node = ctx.as_ref().map_or_else(use_node_ref, |c| c.list_node());
    let orient_copy = CopyProp::from_derived({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref()
                .map_or(Orientation::Horizontal, |c| c.orientation())
        }
    });
    let dis_copy = CopyProp::from_derived(move || ctx.as_ref().is_some_and(|c| c.is_disabled()));

    build_group_container(
        list_node,
        role,
        orient_copy,
        dis_copy,
        id,
        test_id,
        accessibility_label,
        data_slot,
        "choice-group-list",
        class,
        nv_style,
        with,
        children,
    )
}

/// Selectable / toggleable item inside a [`Root`], [`MultiRoot`], or [`List`].
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let group = ChoiceGroupContext::try_use();
    ChoiceItemContext::provide(value.clone());

    let role = group.as_ref().map_or(ChoiceRole::RadioGroup, |g| g.role());
    let dis_prop = disabled.into_copy();
    let effective_disabled = CopyProp::from_derived({
        let group = group.clone();
        move || dis_prop.get() || group.as_ref().is_some_and(|g| g.is_disabled())
    });

    let mut mods = ModifierList::new();
    if let Some(g) = group.as_ref() {
        let g_reg = g.clone();
        let v_reg = value.clone();
        mods.push(table_fn(move |_tx, node| {
            g_reg.register_node(node, v_reg, effective_disabled);
            let g_drop = g_reg;
            on_cleanup(move || {
                g_drop.unregister_node(node);
            });
        }));

        let g_focus = g.clone();
        let v_focus = value.clone();
        mods.push(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| {
                if !untrack(|| effective_disabled.get()) {
                    g_focus.on_item_focus(&v_focus);
                }
            }),
        });

        let g_key = g.clone();
        let v_key = value.clone();
        let act_keys = role.activation_keys();
        mods.push(WhenModifier::new(
            move || !effective_disabled.get(),
            move || {
                let g_key = g_key.clone();
                let v_key = v_key.clone();
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        let ev = cx.event();
                        if untrack(|| effective_disabled.get())
                            || ev.is_composing()
                            || ev.meta()
                            || ev.ctrl()
                            || ev.alt()
                        {
                            return;
                        }
                        if matches_activation_keys(ev, act_keys) {
                            cx.stop_propagation();
                            g_key.activate(&v_key);
                            return;
                        }
                        if g_key
                            .navigate_key(cx.store(), cx.current_target(), ev.key())
                            .is_some()
                        {
                            cx.stop_propagation();
                        }
                    }),
                }
            },
        ));
    }
    mods.extend_list(with);

    let tab_index = OptProp::Derived(Box::new({
        let group = group.clone();
        let v = value.clone();
        move || {
            Some(if effective_disabled.get() {
                -1i16
            } else if let Some(ref g) = group {
                if g.is_tab_stop(&v) { 0i16 } else { -1i16 }
            } else {
                0i16
            })
        }
    }));

    let aria_state = group.as_ref().map(|g| {
        let g = g.clone();
        let v = value.clone();
        OptProp::Derived(Box::new(move || {
            Some(if g.is_selected(&v) {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });

    let on_press = group.map(|g| {
        let v = value.clone();
        Callback::new(move |()| {
            if !untrack(|| effective_disabled.get()) {
                g.activate(&v);
            }
        })
    });

    let mut b = Pressable::builder()
        .disabled(Prop::Derived(Box::new(move || effective_disabled.get())))
        .tab_index(tab_index)
        .role(role.item_role())
        .activation_keys(PressActivationKeys::None)
        .id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "choice-group-item"))
        .accessibility_label(accessibility_label)
        .aria_controls(aria_controls)
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);

    if let Some(state_prop) = aria_state {
        b = match role {
            ChoiceRole::RadioGroup => b.aria_checked(state_prop),
            ChoiceRole::TabList => b.aria_selected(state_prop),
            ChoiceRole::ToggleGroup => b.aria_pressed(state_prop),
        };
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}
