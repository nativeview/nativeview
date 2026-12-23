//! Preview, interactive accessory, and deferred async menu components for [`super`] (`context_menu`).

use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, ContextMenuItem,
};
use nativeview_reactive::{create_effect, on_cleanup, try_use_context, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{Overlay, OverlayLayer};
use nativeview_view::{
    component, use_node_rect, use_node_ref, ChildrenFn, ModifierList, Node, OptProp, Prop, Show,
    View, WhenTableModifier,
};

use crate::overlay::overlay_modifiers;

use super::state::{ContextMenuContext, DeferredState, RegisteredAccessory};

fn offscreen_native_style(base: TypedStyle) -> TypedStyle {
    // Keep laid out off-screen with non-zero bounds so native snapshot/hosting APIs see valid
    // geometry (`Display::None` would collapse layout to 0x0).
    base.position_absolute()
        .inset_left_px(-10_000.0)
        .opacity(0.0)
        .pointer_events_none()
}

/// Custom lifted preview slot rendered above [`super::Content`] while open (custom mode) or laid
/// out off-screen and bound into [`nativeview_context_menu::ContextMenuSpec::preview`]
/// (`custom_node_id`) in native mode.
#[component]
pub fn Preview(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    if let Some(c) = ctx.as_ref() {
        c.register_preview();
        let c_clean = c.clone();
        on_cleanup(move || c_clean.unregister_preview());
    }

    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let should_mount = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.is_native() || c.open.get())
    }));
    Show::new(should_mount, move || {
        let ctx_inner = ctx.clone();
        let ctx_style = ctx.clone();
        let mut mods = ModifierList::new();
        if let Some(c) = ctx.as_ref() {
            let is_custom = Prop::Derived(Box::new({
                let c = c.clone();
                move || !c.is_native()
            }));
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            mods.push(WhenTableModifier::<Overlay, _, _>::new(is_custom, move || {
                overlay_modifiers(
                    OverlayLayer::Popover,
                    open_copy,
                    CopyProp::from_static(false),
                    CopyProp::from_static(false),
                )
            }));
        }
        let mut node = Node::new()
            .data_slot("context-menu-preview")
            .class(move || class_copy.get())
            .with(mods)
            .on_press(move |_| {
                if let Some(c) = ctx_inner.as_ref() {
                    c.dispatch_preview_commit();
                    c.set_open(false);
                }
            });
        if let Some(c) = ctx.as_ref() {
            node = node.node_ref(c.preview_node);
        }
        node = node.style(move || {
            let base = nv_copy.get().unwrap_or_default();
            let Some(c) = ctx_style.as_ref() else {
                return base;
            };
            if c.is_native() {
                offscreen_native_style(base)
            } else if let Some(pv) = c.compute_custom_layout().preview {
                base.position_fixed()
                    .inset_left_px(pv.x)
                    .inset_top_px(pv.y)
            } else {
                base.position_fixed()
            }
        });
        node.child(children.call())
    })
}

/// Interactive companion overlay slot (such as a reaction pill bar, quick-action strip, or badge)
/// anchored to [`Preview`] or [`super::Content`] in custom mode, or laid out off-screen and bound
/// into [`nativeview_context_menu::ContextMenuSpec::accessories`] in native mode.
///
/// Multiple `Accessory` children may be mounted inside one [`super::Root`] (up to
/// `CONTEXT_MENU_MAX_ACCESSORIES`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Accessory(
    #[prop(default = AccessoryLocation::Preview)] location: Prop<AccessoryLocation>,
    #[prop(default = AccessoryEdge::Top)] edge: Prop<AccessoryEdge>,
    #[prop(default = AccessoryAlignment::Center)] alignment: Prop<AccessoryAlignment>,
    #[prop(default = 0.0)] offset_x: Prop<f32>,
    #[prop(default = -12.0)] offset_y: Prop<f32>,
    #[prop(default = true)] interactive: Prop<bool>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let acc_node = use_node_ref();
    let acc_rect = use_node_rect(acc_node);
    let location_copy = location.into_copy();
    let edge_copy = edge.into_copy();
    let alignment_copy = alignment.into_copy();
    let offset_x_copy = offset_x.into_copy();
    let offset_y_copy = offset_y.into_copy();
    let interactive_copy = interactive.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();

    let key = ctx.as_ref().map(|c| {
        let key = c.alloc_accessory_key();
        c.register_accessory(RegisteredAccessory {
            key,
            node_ref: acc_node,
            rect: acc_rect,
            location: location_copy,
            edge: edge_copy,
            alignment: alignment_copy,
            offset_x: offset_x_copy,
            offset_y: offset_y_copy,
            interactive: interactive_copy,
        });
        let c_clean = c.clone();
        on_cleanup(move || c_clean.unregister_accessory(key));
        key
    });

    let should_mount = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.is_native() || c.open.get())
    }));
    Show::new(should_mount, move || {
        let ctx_style = ctx.clone();
        let mut mods = ModifierList::new();
        if let Some(c) = ctx.as_ref() {
            let is_custom = Prop::Derived(Box::new({
                let c = c.clone();
                move || !c.is_native()
            }));
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            mods.push(WhenTableModifier::<Overlay, _, _>::new(is_custom, move || {
                overlay_modifiers(
                    OverlayLayer::Popover,
                    open_copy,
                    CopyProp::from_static(false),
                    CopyProp::from_static(false),
                )
            }));
        }
        let mut node = Node::new()
            .data_slot("context-menu-accessory")
            .node_ref(acc_node)
            .class(move || class_copy.get())
            .with(mods);
        node = node.style(move || {
            let base = nv_copy.get().unwrap_or_default();
            let Some(c) = ctx_style.as_ref() else {
                return base;
            };
            if c.is_native() {
                offscreen_native_style(base)
            } else {
                let layout = c.compute_custom_layout();
                let mut st = base.position_fixed();
                if let Some(k) = key
                    && let Some((_, rect)) = layout.accessories.iter().find(|(ak, _)| *ak == k)
                {
                    st = st.inset_left_px(rect.x).inset_top_px(rect.y);
                }
                if !interactive_copy.get() {
                    st = st.pointer_events_none();
                }
                st
            }
        });
        node.child(children.call())
    })
}

/// Deferred async menu element (`UIDeferredMenuElement` equivalent):
/// - In `Native` / `NativePopup` mode: registers `on_request` against `deferred_id` without
///   mounting any phantom DOM node, and publishes `resolved_items` reactively into
///   `nv.res.context_menu_deferred` (cleaning up on unmount or when `resolved_items` becomes `None`).
/// - In `Custom` mode: invokes `on_request` reactively when the menu opens while
///   `state == DeferredState::Idle`, showing `loading` while loading and `children` once ready.
#[component]
pub fn Deferred(
    #[prop(default = 0)] deferred_id: u32,
    state: Prop<DeferredState>,
    #[prop(default)] resolved_items: OptProp<Vec<ContextMenuItem>>,
    #[prop(optional, strip_option, into)] on_request: Option<nativeview_reactive::Callback<()>>,
    loading: ChildrenFn,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let state_copy = state.into_copy();
    let resolved_copy = resolved_items.into_copy();

    if let Some(c) = ctx.as_ref() {
        if let Some(cb) = on_request {
            c.register_deferred_handler(deferred_id, cb);
        }
        let c_clean = c.clone();
        on_cleanup(move || {
            c_clean.unregister_deferred_handler(deferred_id);
            c_clean.remove_deferred_entry(deferred_id);
        });
        let c_res = c.clone();
        create_effect(move || match resolved_copy.get() {
            Some(items) => c_res.resolve_deferred(deferred_id, items),
            None => c_res.remove_deferred_entry(deferred_id),
        });
    }

    let ctx_req = ctx.clone();
    create_effect(move || {
        let should_request = ctx_req
            .as_ref()
            .is_none_or(|c| !c.is_native() && c.open.get());
        if should_request
            && state_copy.get() == DeferredState::Idle
            && let Some(cb) = on_request
        {
            nativeview_reactive::untrack(|| {
                let _ = cb.try_call(());
            });
        }
    });

    let is_custom = Prop::Derived(Box::new(move || {
        ctx.as_ref().is_none_or(|c| !c.is_native())
    }));

    Show::new(is_custom, move || {
        let is_ready = Prop::Derived(Box::new(move || state_copy.get() == DeferredState::Ready));
        let is_loading = Prop::Derived(Box::new(move || {
            matches!(state_copy.get(), DeferredState::Idle | DeferredState::Loading)
        }));
        let loading = loading.clone();
        let children = children.clone();
        Node::new()
            .data_slot("context-menu-deferred")
            .child(Show::new(is_loading, move || loading.call()))
            .child(Show::new(is_ready, move || children.call()))
    })
}
