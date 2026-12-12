//! Core structural compound components (`Root`, `Trigger`, `Content`, `Preview`,
//! `AuxiliaryPreview`, `Deferred`) wired to `nv.context_menu` + `PresentationPolicy`.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::{
    decode_context_menu_event, ContextMenu as ContextMenuTable, ContextMenuDeferred,
    ContextMenuEvent, ContextMenuEventData, ContextMenuItem, ContextMenuSpec, ContextMenuValue,
    PreviewConfig,
};
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, Callback, CopyProp,
    LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, Interaction, OverlayLayer};
use nativeview_view::{
    component, table_effect, table_fn, use_controlled_signal, use_node_ref, AnyModifier, AnyView,
    AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    TypedEventModifier, View, WhenModifier, WhenTableModifier,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close};
#[cfg(feature = "overlays")]
use crate::positioning::{compute_overlay_position, Placement, PositionOptions, Rect, Size, Viewport};
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationPolicy,
};

use super::state::{
    handle_menu_keydown, ContextMenuContext, DeferredState, MenuLevelContext,
};

#[cfg(feature = "web-html")]
pub(super) fn data_attrs_modifier(
    pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> ModifierList {
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(pairs)),
        |tx, node, entries: &Vec<(String, String)>| {
            if entries.is_empty() {
                if tx.store().has::<HtmlDataAttrs>(node) {
                    tx.detach::<HtmlDataAttrs>(node);
                }
            } else {
                let list = DataAttrList::from_pairs(entries.clone());
                tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
            }
        },
    ))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn data_attrs_modifier(
    _pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> ModifierList {
    ModifierList::new()
}

/// Root provider coordinating open state, [`PresentationPolicy`], native `nv.context_menu`
/// [`ContextMenuSpec`] / [`ContextMenuDeferred`] wiring, and [`PreviewConfig`] for a compound
/// ContextMenu.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] spec: OptProp<ContextMenuSpec>,
    #[prop(default)] deferred: OptProp<ContextMenuDeferred>,
    #[prop(default)] preview: OptProp<PreviewConfig>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<u32>>,
    #[prop(optional, strip_option, into)] on_deferred_request: Option<Callback<u32>>,
    #[prop(optional, strip_option, into)] on_will_open: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_did_open: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_will_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_did_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_preview_press: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-context-menu", explicit.as_deref());

    let pres_copy = presentation.into_copy();
    let initial_mode = untrack(|| use_presentation_mode(pres_copy.get(), PresentationCaps::ALL));
    let presentation_sig = LocalSignal::new(initial_mode);
    create_effect(move || {
        let next = use_presentation_mode(pres_copy.get(), PresentationCaps::ALL);
        presentation_sig.set_if_changed(next);
    });

    provide_context(ContextMenuContext {
        open: open_sig,
        latch,
        disabled: disabled.into_copy(),
        presentation: presentation_sig,
        anchor_point: LocalSignal::new(None),
        spec: spec.into_copy(),
        deferred_prop: deferred.into_copy(),
        deferred_entries: LocalSignal::new((0, Vec::new())),
        deferred_handlers: Rc::new(RefCell::new(Vec::new())),
        preview_config: preview.into_copy(),
        preview_node: use_node_ref(),
        aux_preview_node: use_node_ref(),
        content_id: format!("{base}-content"),
        label: accessibility_label.into_copy(),
        on_action,
        on_deferred_request,
        on_will_open,
        on_did_open,
        on_will_close,
        on_did_close,
        on_preview_press,
    });

    children
}

/// Target region that binds `nv.context_menu` (when resolved to `Native` / `NativePopup`) or
/// opens the custom `OverlayLayer` menu on right-click / secondary-press (when `Custom`).
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    if let Some(c) = ctx {
        let is_native = Prop::Derived(Box::new({
            let c = c.clone();
            move || c.is_native()
        }));
        let is_custom = Prop::Derived(Box::new({
            let c = c.clone();
            move || !c.is_native()
        }));

        // Native / NativePopup path: attach `nv.context_menu` row + all 7 `ContextMenuEvent`s.
        let c_native = c.clone();
        mods.push(WhenTableModifier::<ContextMenuTable, _, _>::new(
            is_native,
            move || {
                let mut native_mods = ModifierList::new();
                let c_row = c_native.clone();
                let row_prop = Prop::Derived(Box::new(move || ContextMenuValue {
                    spec: Some(c_row.build_effective_spec()),
                    deferred_resolution: c_row.build_effective_deferred(),
                    disabled: dis_copy.get() || c_row.disabled.get(),
                    label: c_row.label.get().map(Cow::into_owned).unwrap_or_default(),
                }));
                native_mods.push(table_effect(row_prop, |tx, node, val: &ContextMenuValue| {
                    val.write(tx, node);
                }));

                for ev_kind in [
                    ContextMenuEvent::Action,
                    ContextMenuEvent::WillOpen,
                    ContextMenuEvent::DidOpen,
                    ContextMenuEvent::WillClose,
                    ContextMenuEvent::DidClose,
                    ContextMenuEvent::DeferredRequest,
                    ContextMenuEvent::PreviewCommit,
                ] {
                    let c_ev = c_native.clone();
                    native_mods.push(TypedEventModifier::<ContextMenuTable> {
                        event: ev_kind,
                        listener: Rc::new(move |cx| {
                            let Some(decoded) = decode_context_menu_event(cx.event()) else {
                                return;
                            };
                            match decoded {
                                ContextMenuEventData::Action { item_id } => {
                                    c_ev.dispatch_action(item_id);
                                }
                                ContextMenuEventData::WillOpen => c_ev.dispatch_will_open(),
                                ContextMenuEventData::DidOpen => c_ev.dispatch_did_open(),
                                ContextMenuEventData::WillClose => c_ev.dispatch_will_close(),
                                ContextMenuEventData::DidClose => c_ev.dispatch_did_close(),
                                ContextMenuEventData::DeferredRequest { deferred_id } => {
                                    c_ev.dispatch_deferred_request(deferred_id);
                                }
                                ContextMenuEventData::PreviewCommit => {
                                    c_ev.dispatch_preview_commit();
                                }
                            }
                        }),
                    });
                }
                native_mods
            },
        ));

        // Custom path: capture pointer (x, y) on `InteractionEvent::ContextMenu` and open overlay.
        mods.push(WhenModifier::new(is_custom, move || {
            let c_open = c.clone();
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::ContextMenu,
                listener: Rc::new(move |cx| {
                    if untrack(|| dis_copy.get() || c_open.disabled.get()) {
                        return;
                    }
                    let ev = cx.event();
                    let (x, y) = (ev.x(), ev.y());
                    if x.is_finite() && y.is_finite() {
                        let _ = c_open.anchor_point.try_set(Some((x, y)));
                    }
                    c_open.set_open(true);
                }),
            }
        }));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot("context-menu-trigger")
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Custom lifted preview slot rendered while the context menu is open (custom mode) or mounted
/// hidden and bound into [`ContextMenuSpec::preview`] (`custom_node_id`) in native mode.
#[component]
pub fn Preview(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let should_mount = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.is_native() || c.open.get())
    }));
    Show::new(should_mount, move || {
        let ctx_inner = ctx.clone();
        let ctx_style = ctx.clone();
        let mut node = Node::new()
            .data_slot("context-menu-preview")
            .class(move || class_copy.get())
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
            let mut st = nv_copy.get().unwrap_or_default();
            if ctx_style.as_ref().is_some_and(ContextMenuContext::is_native) {
                st = st.display(Display::None);
            }
            st
        });
        node.child(children.call())
    })
}

/// Companion reaction bar / quick-action slot rendered alongside [`Preview`] while open (custom
/// mode) or bound into [`ContextMenuSpec::auxiliary_preview_node_id`] in native mode.
#[component]
pub fn AuxiliaryPreview(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let should_mount = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.is_native() || c.open.get())
    }));
    Show::new(should_mount, move || {
        let ctx_style = ctx.clone();
        let mut node = Node::new()
            .data_slot("context-menu-auxiliary-preview")
            .class(move || class_copy.get());
        if let Some(c) = ctx.as_ref() {
            node = node.node_ref(c.aux_preview_node);
        }
        node = node.style(move || {
            let mut st = nv_copy.get().unwrap_or_default();
            if ctx_style.as_ref().is_some_and(ContextMenuContext::is_native) {
                st = st.display(Display::None);
            }
            st
        });
        node.child(children.call())
    })
}

type ComputePosFn = Rc<dyn Fn(f32, f32) -> (f32, f32, Option<f32>, Option<f32>)>;

#[allow(clippy::too_many_arguments)]
fn build_content(
    id: OptTextProp,
    test_id: OptTextProp,
    compute_pos: ComputePosFn,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let id_copy = id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let extra_with = Rc::new(RefCell::new(Some(with)));

    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| !c.is_native() && c.open.get())
    }));

    Show::new(is_open, move || {
        let level = MenuLevelContext::new(None);
        provide_context(level.clone());

        let mut mods = ModifierList::new();
        mods.push(table_fn(|tx, node| {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(-1))
                .roving_focus_group(true);
        }));
        let mut cid = None;
        let mut close_hook = None;

        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            let c_close = c.clone();
            let on_close = Callback::new(move |()| c_close.set_open(false));
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Menu,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(true),
            ));

            let c_key = c.clone();
            let lvl_key = level.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    handle_menu_keydown(cx, &c_key, &lvl_key, None);
                }),
            }));

            let c_anchor = c.clone();
            let pos_data = Rc::clone(&compute_pos);
            mods.extend_list(data_attrs_modifier(move || {
                if let Some((x, y)) = c_anchor.anchor_point.get() {
                    let (px, py, _, _) = pos_data(x, y);
                    vec![
                        ("x".to_owned(), format!("{px:.2}")),
                        ("y".to_owned(), format!("{py:.2}")),
                    ]
                } else {
                    Vec::new()
                }
            }));

            cid = Some(
                untrack(|| id_copy.get())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| c.content_id.clone()),
            );
            close_hook = Some((open_copy, on_close));
        }
        if let Some(w) = extra_with.borrow_mut().take() {
            mods.extend_list(w);
        }

        let ctx_style = ctx.clone();
        let pos_style = Rc::clone(&compute_pos);
        let style_fn = move || {
            let mut st = nv_copy.get().unwrap_or_default();
            if let Some(c) = ctx_style.as_ref()
                && let Some((x, y)) = c.anchor_point.get()
            {
                let (px, py, max_w, max_h) = pos_style(x, y);
                st = st.position_fixed().inset_left_px(px).inset_top_px(py);
                if let Some(mw) = max_w {
                    st = st.max_width_px(mw);
                }
                if let Some(mh) = max_h {
                    st = st.max_height_px(mh);
                }
            }
            st
        };

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("context-menu-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get())
            .style(style_fn)
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        node.child(children.call())
    })
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with pointer `(x, y)` anchoring, roving focus (`ArrowUp`/`ArrowDown`/`Home`/
/// `End`/`Escape`), and submenu coordination.
#[cfg(feature = "overlays")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Content(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let compute_pos: ComputePosFn = Rc::new(move |x, y| {
        if let Some(vp) = viewport.get() {
            let opts = position_options.get().unwrap_or_else(|| {
                PositionOptions::new(Placement::BottomStart).with_offset(0.0)
            });
            let sz = overlay_size.get().unwrap_or_else(|| Size::new(200.0, 160.0));
            let pos = compute_overlay_position(Rect::new(x, y, 1.0, 1.0), sz, vp, &opts);
            (pos.x, pos.y, pos.max_width, pos.max_height)
        } else {
            (x, y, None, None)
        }
    });
    build_content(id, test_id, compute_pos, class, nv_style, with, children)
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with pointer `(x, y)` anchoring, roving focus (`ArrowUp`/`ArrowDown`/`Home`/
/// `End`/`Escape`), and submenu coordination.
#[cfg(not(feature = "overlays"))]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Content(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let compute_pos: ComputePosFn = Rc::new(|x, y| (x, y, None, None));
    build_content(id, test_id, compute_pos, class, nv_style, with, children)
}

/// Deferred async menu element (`UIDeferredMenuElement` equivalent):
/// - In `Native` / `NativePopup` mode: registers `on_request` against `deferred_id` so incoming
///   `ContextMenuEvent::DeferredRequest` triggers the loader, and publishes `resolved_items`
///   reactively into `nv.res.context_menu_deferred`.
/// - In `Custom` mode: invokes `on_request` lazily on mount when `state == DeferredState::Idle`,
///   showing `loading` while loading and `children` once `state == DeferredState::Ready`.
#[component]
pub fn Deferred(
    #[prop(default = 0)] deferred_id: u32,
    state: Prop<DeferredState>,
    #[prop(default)] resolved_items: OptProp<Vec<ContextMenuItem>>,
    #[prop(optional, strip_option, into)] on_request: Option<Callback<()>>,
    loading: ChildrenFn,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let state_copy = state.into_copy();
    let resolved_copy = resolved_items.into_copy();

    if let Some(c) = ctx.as_ref() {
        if let Some(cb) = on_request {
            c.register_deferred_handler(deferred_id, cb);
            let c_clean = c.clone();
            on_cleanup(move || {
                c_clean.unregister_deferred_handler(deferred_id);
            });
        }
        let c_res = c.clone();
        create_effect(move || {
            if let Some(items) = resolved_copy.get() {
                c_res.resolve_deferred(deferred_id, items);
            }
        });
    }

    if untrack(|| ctx.as_ref().is_none_or(|c| !c.is_native()))
        && untrack(|| state_copy.get()) == DeferredState::Idle
        && let Some(cb) = on_request
    {
        let _ = cb.try_call(());
    }

    let is_ready = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref().is_none_or(|c| !c.is_native()) && state_copy.get() == DeferredState::Ready
        }
    }));
    let is_loading = Prop::Derived(Box::new(move || {
        ctx.as_ref().is_none_or(|c| !c.is_native())
            && matches!(state_copy.get(), DeferredState::Idle | DeferredState::Loading)
    }));

    Node::new()
        .data_slot("context-menu-deferred")
        .child(Show::new(is_loading, move || loading.call()))
        .child(Show::new(is_ready, move || children.call()))
}
