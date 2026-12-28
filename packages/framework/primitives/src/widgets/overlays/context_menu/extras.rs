//! Preview, interactive accessory, and deferred async menu components for [`super`] (`context_menu`).

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_context_menu::policy::menu_backdrop_color;
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition, ContextMenuItem,
    PreviewSize,
};
use nativeview_reactive::{
    Callback, CopyProp, create_effect, on_cleanup, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{Overflow, Overlay, OverlayLayer, PointerEvents};
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, Node, OptProp, Prop, Show, View, component, table_effect,
    use_node_rect, use_node_ref, use_theme_values,
};

use crate::overlay::{overlay_modifiers, with_overlay_close};

use super::state::{
    ContextMenuContext, DeferredState, MenuLevelContext, RegisteredAccessory, RegisteredPreview,
};
use super::view::popover_semantics_modifier;

fn offscreen_native_style(base: TypedStyle) -> TypedStyle {
    // Keep laid out off-screen with non-zero bounds so native snapshot/hosting APIs see valid
    // geometry (`Display::None` would collapse layout to 0x0).
    base.position_absolute()
        .inset_left_px(-10_000.0)
        .opacity(0.0)
        .pointer_events_none()
}

fn native_slot_style(base: TypedStyle, presenting: bool, interactive: bool) -> TypedStyle {
    if !presenting {
        return offscreen_native_style(base);
    }
    let st = base
        .position_absolute()
        .inset_left_px(-10_000.0)
        .opacity(1.0);
    if interactive {
        st.pointer_events(PointerEvents::Auto)
    } else {
        st.pointer_events_none()
    }
}

/// Builds the canonical `Overlay(Menu, OPEN | LIGHT_DISMISS | CLOSE_ON_ESCAPE)` + Web
/// `popover="auto"` + `return_focus_id` modifiers shared by plain `Content` and unified
/// `context-menu-stack` Custom overlays.
///
/// `mounted_copy` keeps `OverlayFlags::OPEN` set through exit animations while logical `c.open`
/// releases `CLOSE_ON_ESCAPE` and `LIGHT_DISMISS` immediately upon logical close.
pub(super) fn build_overlay_shell_mods(
    c: &ContextMenuContext,
    mounted_copy: CopyProp<bool>,
) -> (ModifierList, CopyProp<bool>, Callback<()>) {
    let open_copy = CopyProp::from_derived({
        let s = c.open.clone();
        move || s.get()
    });
    let c_close = c.clone();
    let on_close = Callback::new(move |()| c_close.set_open(false));
    let mut mods = ModifierList::new();
    mods.extend_list(overlay_modifiers(
        OverlayLayer::Menu,
        mounted_copy,
        open_copy,
        open_copy,
    ));
    mods.extend_list(popover_semantics_modifier(mounted_copy, open_copy));
    let c_ret = c.clone();
    mods.push(table_effect(
        Prop::Derived(Box::new(move || {
            c_ret.return_focus_id.get().unwrap_or_default()
        })),
        |tx, node, target: &String| {
            tx.edit::<Overlay>(node).return_focus_id(target);
        },
    ));
    (mods, open_copy, on_close)
}

/// Mounts `Preview`, all registered `Accessory` views, and `menu_view` inside one transparent
/// top-layer `Overlay(Menu, LIGHT_DISMISS)` + `popover="auto"` stack container so clicks inside
/// interactive `Accessory` / `Preview` slots never light-dismiss the menu and all pieces share the
/// top layer.
pub(super) fn wrap_custom_stack(
    c: &ContextMenuContext,
    level: &MenuLevelContext,
    mounted_copy: CopyProp<bool>,
    menu_view: AnyView,
) -> AnyView {
    let (ov_mods, open_copy, on_close) = build_overlay_shell_mods(c, mounted_copy);
    let preview_view = untrack(|| c.lifts_preview().then(|| c.preview_slot.get()).flatten())
        .map(|pv| render_custom_preview(c, &pv));
    let acc_views: Vec<AnyView> = untrack(|| c.accessories.get())
        .iter()
        .map(|acc| render_custom_accessory(c, level, acc))
        .collect();
    let mut stack = Node::new()
        .data_slot("context-menu-stack")
        .style(
            TypedStyle::new()
                .position_fixed()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .width_px(0.0)
                .height_px(0.0)
                .overflow(Overflow::Visible)
                .pointer_events_none(),
        )
        .with(ov_mods);
    stack = with_overlay_close(stack, open_copy, on_close).child(backdrop(c));
    if let Some(pv) = preview_view {
        stack = stack.child(pv);
    }
    for av in acc_views {
        stack = stack.child(av);
    }
    AnyView::new(stack.child(menu_view))
}

/// The layer behind the stack. It dims the page under a lifted preview and lets every pointer
/// through, so a tap on it is a tap outside the menu.
fn backdrop(c: &ContextMenuContext) -> AnyView {
    let c_style = c.clone();
    AnyView::new(
        Node::new()
            .data_slot("context-menu-backdrop")
            .node_ref(c.backdrop_node)
            .style(move || {
                let st = TypedStyle::new()
                    .position_fixed()
                    .inset_left_px(0.0)
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .pointer_events_none();
                if c_style.lifts_preview() {
                    st.bg(menu_backdrop_color(use_theme_values().is_dark).into())
                } else {
                    st
                }
            }),
    )
}

/// Renders the registered [`Preview`] inside `Content`'s Custom-mode top-layer stack container so
/// `Preview`, `Accessory`, and `Content` share one `Overlay(LIGHT_DISMISS)` / `popover="auto"` root.
fn render_custom_preview(ctx: &ContextMenuContext, pv: &RegisteredPreview) -> AnyView {
    let ctx_press = ctx.clone();
    let ctx_style = ctx.clone();
    let class_copy = pv.class;
    let nv_copy = pv.nv_style;
    AnyView::new(
        Node::new()
            .data_slot("context-menu-preview")
            .node_ref(ctx.preview_node)
            .class(move || class_copy.get())
            .on_press(move |_| {
                ctx_press.dispatch_preview_commit();
                ctx_press.set_open(false);
            })
            .style(move || {
                let base = nv_copy.get().unwrap_or_default();
                let mut st = base.position_fixed().pointer_events(PointerEvents::Auto);
                if let Some(rect) = ctx_style.compute_custom_layout().preview {
                    st = st.inset_left_px(rect.x).inset_top_px(rect.y);
                }
                st
            })
            .child(pv.children.call()),
    )
}

/// Renders one registered [`Accessory`] inside `Content`'s Custom-mode top-layer stack container.
fn render_custom_accessory(
    ctx: &ContextMenuContext,
    level: &MenuLevelContext,
    acc: &RegisteredAccessory,
) -> AnyView {
    let ctx_style = ctx.clone();
    let class_copy = acc.class;
    let nv_copy = acc.nv_style;
    let interactive_copy = acc.interactive;
    let edge_copy = acc.edge;
    let alignment_copy = acc.alignment;
    let key = acc.key;
    let level = level.clone();
    AnyView::new(
        Node::new()
            .data_slot("context-menu-accessory")
            // One highlight at a time: a row the keyboard or an earlier pointer left it on.
            .on_pointer(InteractionEvent::PointerEnter, move |_| level.leave_rows())
            .node_ref(acc.node_ref)
            .class(move || class_copy.get())
            .style(move || {
                let base = nv_copy.get().unwrap_or_default();
                let layout = ctx_style.compute_custom_layout();
                let mut st = base.position_fixed();
                if let Some((_, rect)) = layout.accessories.iter().find(|(ak, _)| *ak == key) {
                    st = st.inset_left_px(rect.x).inset_top_px(rect.y);
                    if matches!(
                        alignment_copy.get(),
                        AccessoryAlignment::StretchTarget | AccessoryAlignment::StretchScreen
                    ) {
                        match edge_copy.get() {
                            AccessoryEdge::Top | AccessoryEdge::Bottom | AccessoryEdge::Auto => {
                                st = st.width_px(rect.w);
                            }
                            AccessoryEdge::Leading | AccessoryEdge::Trailing => {
                                st = st.height_px(rect.h);
                            }
                        }
                    }
                }
                st.pointer_events(if interactive_copy.get() {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                })
            })
            .child(acc.children.call()),
    )
}

/// Custom lifted preview slot rendered above [`super::Content`] while open (custom mode) or laid
/// out off-screen and bound into [`nativeview_context_menu::ContextMenuSpec::preview`]
/// (`custom_node_id`) in native mode.
#[component]
pub fn Preview(
    #[prop(default)] target_node_id: OptProp<NodeId>,
    #[prop(default)] background_color: OptProp<u32>,
    #[prop(default)] size_mode: OptProp<PreviewSize>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let target_copy = target_node_id.into_copy();
    let bg_copy = background_color.into_copy();
    let size_mode_copy = size_mode.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    if let Some(c) = ctx.as_ref() {
        c.register_preview(RegisteredPreview {
            target_node_id: target_copy,
            background_color: bg_copy,
            size_mode: size_mode_copy,
            class: class_copy,
            nv_style: nv_copy,
            children: children.clone(),
        });
        let c_clean = c.clone();
        on_cleanup(move || c_clean.unregister_preview());
    }

    // Native mode mounts off-screen here so native leaves can host `preview_node`; Custom mode
    // mounts inside `Content`'s unified top-layer stack container.
    let should_mount_native = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(ContextMenuContext::is_native)
    }));
    Show::new(should_mount_native, move || {
        let ctx_style = ctx.clone();
        let mut node = Node::new()
            .data_slot("context-menu-preview")
            .class(move || class_copy.get())
            .style(move || {
                let presenting = ctx_style
                    .as_ref()
                    .is_some_and(|c| c.native_presenting.get());
                native_slot_style(nv_copy.get().unwrap_or_default(), presenting, false)
            });
        if let Some(c) = ctx.as_ref() {
            node = node.node_ref(c.preview_node);
        }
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
    #[prop(default = AccessoryTransition::FadeScale)] transition: Prop<AccessoryTransition>,
    #[prop(default = 0)] transition_delay_ms: Prop<u16>,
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
    let transition_copy = transition.into_copy();
    let transition_delay_copy = transition_delay_ms.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();

    if let Some(c) = ctx.as_ref() {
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
            transition: transition_copy,
            transition_delay_ms: transition_delay_copy,
            class: class_copy,
            nv_style: nv_copy,
            children: children.clone(),
        });
        let c_clean = c.clone();
        on_cleanup(move || c_clean.unregister_accessory(key));
    }

    // Native mode mounts off-screen here so native leaves can host `acc_node`; Custom mode mounts
    // inside `Content`'s unified top-layer stack container.
    let should_mount_native = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(ContextMenuContext::is_native)
    }));
    Show::new(should_mount_native, move || {
        let ctx_style = ctx.clone();
        Node::new()
            .data_slot("context-menu-accessory")
            .node_ref(acc_node)
            .class(move || class_copy.get())
            .style(move || {
                let presenting = ctx_style
                    .as_ref()
                    .is_some_and(|c| c.native_presenting.get());
                native_slot_style(
                    nv_copy.get().unwrap_or_default(),
                    presenting,
                    interactive_copy.get(),
                )
            })
            .child(children.call())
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
            matches!(
                state_copy.get(),
                DeferredState::Idle | DeferredState::Loading
            )
        }));
        let loading = loading.clone();
        let children = children.clone();
        Node::new()
            .data_slot("context-menu-deferred")
            .child(Show::new(is_loading, move || loading.call()))
            .child(Show::new(is_ready, move || children.call()))
    })
}
