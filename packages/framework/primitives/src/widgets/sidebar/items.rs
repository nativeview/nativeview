//! Interactive navigation [`Item`] and collapsible nested [`Subgroup`] primitives for
//! [`crate::widgets::sidebar`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, create_effect, on_cleanup, provide_context, try_use_context,
    untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState, Display, Interaction};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View, WhenModifier, component, table_fn,
};

use crate::id::use_instance_id;
use crate::pressable::{PressActivationKeys, Pressable, is_activation_key};
use crate::widgets::glide::context::glide_target_mod_visible;

use super::context::{SidebarContext, SidebarParentContext};
use super::shell::slot_or_default;
use super::state::SidebarEntry;

/// Interactive sidebar navigation item participating in active selection (`aria-current="page"`),
/// DOM/tree-order roving keyboard navigation, and the enclosing [`crate::widgets::glide::Scope`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] has_children: bool,
    #[prop(default = true)] selectable: bool,
    /// When `true` (default), attaches the gliding anchor modifier directly onto this button node.
    /// Set `false` when an outer composite row (such as a selectable `SidebarSubgroup` header
    /// containing a sibling disclosure chevron) owns the row's single anchor target.
    #[prop(default = true)]
    attach_glide_target: bool,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = SidebarContext::try_use();
    let parent_ctx = try_use_context::<SidebarParentContext>();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();
    let visible_prop = parent_ctx
        .as_ref()
        .map_or_else(|| CopyProp::from_static(true), |p| p.visible);

    let mut mods = if attach_glide_target {
        glide_target_mod_visible(
            value.clone(),
            Prop::Derived(Box::new(move || dis_copy.get())),
            visible_prop,
        )
    } else {
        ModifierList::new()
    };

    if let Some(ref c) = ctx {
        let c_reg = c.clone();
        let entry = SidebarEntry {
            id: value.clone(),
            parent_id: parent_ctx.as_ref().map(|p| p.parent_id.clone()),
            has_children,
            disabled: untrack(|| dis_copy.get()),
            selectable,
        };
        let id_drop = value.clone();
        mods.push(table_fn(move |_tx, node| {
            c_reg.register_entry(Some(node), entry, dis_copy);
            let c_drop = c_reg;
            on_cleanup(move || c_drop.unregister_entry(Some(node), &id_drop));
        }));

        let c_focus = c.clone();
        let v_focus = value.clone();
        mods.push(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| {
                if !untrack(|| dis_copy.get()) {
                    c_focus.on_item_focus(&v_focus);
                }
            }),
        });

        let c_key = c.clone();
        let v_key = value.clone();
        let cb_key = on_press;
        mods.push(WhenModifier::new(
            move || !dis_copy.get(),
            move || {
                let c_key = c_key.clone();
                let v_key = v_key.clone();
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        let ev = cx.event();
                        if untrack(|| dis_copy.get())
                            || ev.is_composing()
                            || ev.meta()
                            || ev.ctrl()
                            || ev.alt()
                        {
                            return;
                        }
                        if is_activation_key(ev) {
                            // `prevent_default()` suppresses `<button>`'s synthetic Web `click`
                            // so `Enter`/`Space` activates exactly once and never scrolls.
                            cx.prevent_default();
                            cx.stop_propagation();
                            if selectable {
                                c_key.select(v_key.clone());
                            } else if has_children && !untrack(|| c_key.is_rail()) {
                                let _ = c_key.toggle_expanded(&v_key);
                            }
                            if let Some(cb) = cb_key {
                                let _ = cb.try_call(());
                            }
                            return;
                        }
                        if c_key.navigate_key(cx.store(), cx.current_target(), &v_key, ev.key()) {
                            cx.prevent_default();
                            cx.stop_propagation();
                        }
                    }),
                }
            },
        ));
    }

    mods.extend_list(with);

    let tab_index = OptProp::Derived(Box::new({
        let ctx = ctx.clone();
        let v = value.clone();
        move || {
            Some(if dis_copy.get() {
                -1i16
            } else if let Some(ref c) = ctx {
                if c.is_tab_stop(&v) { 0i16 } else { -1i16 }
            } else {
                0i16
            })
        }
    }));

    let aria_current = OptProp::Derived(Box::new({
        let ctx = ctx.clone();
        let v = value.clone();
        move || {
            ctx.as_ref()
                .and_then(|c| c.is_active(&v).then_some(AriaCurrent::Page))
        }
    }));

    let press_cb = Callback::new({
        let ctx = ctx.clone();
        let v = value.clone();
        move |()| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            if let Some(ref c) = ctx {
                if selectable {
                    c.select(v.clone());
                } else if has_children && !untrack(|| c.is_rail()) {
                    let _ = c.toggle_expanded(&v);
                }
            }
            if let Some(cb) = on_press {
                let _ = cb.try_call(());
            }
        }
    });

    let item_style = OptProp::Derived(Box::new(move || {
        Some(
            TypedStyle::new()
                .position_relative()
                .z_index(1)
                .merge_opt(nv_copy.get().as_ref()),
        )
    }));

    Pressable::builder()
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .tab_index(tab_index)
        .role(AriaRole::Button)
        .activation_keys(PressActivationKeys::None)
        .aria_current(aria_current)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .on_press(press_cb)
        .id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-item"))
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(item_style)
        .with(mods)
        .children(children)
        .build()
}

/// Isolated child owner component so `provide_context(SidebarParentContext)` scopes strictly to
/// nested sublist children and NEVER leaks onto `Subgroup::header` or outer siblings.
#[component]
fn SubgroupChildren(
    parent_id: String,
    depth: u16,
    visible: CopyProp<bool>,
    sublist_id: String,
    sublist_class: CopyProp<StyleSpec>,
    children: ChildrenFn,
) -> impl View {
    provide_context(SidebarParentContext {
        parent_id,
        depth,
        visible,
    });

    Node::new()
        .debug_id(sublist_id)
        .data_slot("sidebar-sublist")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .hidden(move || !visible.get()),
        )
        .class(move || sublist_class.get())
        .style(move || {
            if visible.get() {
                TypedStyle::new()
            } else {
                TypedStyle::new().display(Display::None)
            }
        })
        .child(children.call())
}

/// Collapsible nested branch container providing [`SidebarParentContext`] to its child [`Item`]s
/// so they stay registered under `value` for collapsed-ancestor fallback anchoring and
/// `ArrowLeft` / `ArrowRight` keyboard tree navigation.
///
/// Keeps collapsed child items mounted with `Display::None` + `aria-hidden="true"` so:
/// 1. Initial `default_active` inside a collapsed subgroup resolves onto its parent from Frame 1.
/// 2. Collapsing/re-expanding preserves exact DOM/tree order for keyboard navigation.
/// 3. Zero unmount/remount churn occurs when folding branches.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Subgroup(
    #[prop(into)] value: String,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] sublist_id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] sublist_class: Prop<StyleSpec>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    header: AnyView,
    children: ChildrenFn,
) -> impl View {
    let ctx = SidebarContext::try_use();
    let parent_ctx = try_use_context::<SidebarParentContext>();
    let parent_depth = parent_ctx.as_ref().map_or(0, |p| p.depth);
    let parent_visible = parent_ctx.as_ref().map(|p| p.visible);

    let is_controlled = !matches!(open, OptProp::Static(None));
    let open_copy = open.into_copy();
    let nv_copy = nv_style.into_copy();
    let sublist_class_copy = sublist_class.into_copy();

    let explicit_sublist_id = untrack(|| sublist_id.get()).map(Cow::into_owned);
    let resolved_sublist_id = use_instance_id(
        "nv-sidebar-sublist",
        explicit_sublist_id.as_deref().filter(|s| !s.is_empty()),
    );

    if let Some(ref c) = ctx {
        if is_controlled {
            if let Some(initial) = untrack(|| open_copy.get()) {
                c.set_expanded(&value, initial);
            }
            let c_sync = c.clone();
            let v_sync = value.clone();
            create_effect(move || {
                if let Some(o) = open_copy.get() {
                    c_sync.set_expanded(&v_sync, o);
                }
            });
            let handler = Callback::new(move |next: bool| {
                if let Some(cb) = on_open_change {
                    let _ = cb.try_call(next);
                }
            });
            c.register_expand_handler(value.clone(), handler);
            let c_drop = c.clone();
            let v_drop = value.clone();
            on_cleanup(move || c_drop.unregister_expand_handler(&v_drop));
        } else {
            if default_open {
                c.set_expanded(&value, true);
            }
            if let Some(cb) = on_open_change {
                let c_cb = c.clone();
                let v_cb = value.clone();
                let prev = LocalSignal::new(untrack(|| c_cb.is_expanded(&v_cb)));
                create_effect(move || {
                    let cur = c_cb.is_expanded(&v_cb);
                    if untrack(|| prev.get()) != cur {
                        let _ = prev.try_set(cur);
                        let _ = cb.try_call(cur);
                    }
                });
            }
        }
    }

    let show_children = CopyProp::from_derived({
        let ctx = ctx.clone();
        let v = value.clone();
        move || {
            if let Some(pv) = parent_visible
                && !pv.get()
            {
                return false;
            }
            if ctx.as_ref().is_some_and(SidebarContext::is_rail) {
                return false;
            }
            if is_controlled {
                open_copy.get().unwrap_or(false)
            } else {
                ctx.as_ref().is_some_and(|c| c.is_expanded(&v))
            }
        }
    });

    let sublist = SubgroupChildren::builder()
        .parent_id(value)
        .depth(parent_depth.saturating_add(1))
        .visible(show_children)
        .sublist_id(resolved_sublist_id)
        .sublist_class(sublist_class_copy)
        .children(children)
        .build();

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-subgroup"))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(header).child(sublist)
}
