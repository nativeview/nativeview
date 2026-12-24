//! Core structural compound components (`Root`, `Trigger`, `Content`) wired to
//! `nv.context_menu` + `PresentationPolicy`.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::{
    decode_context_menu_event, ContextMenu as ContextMenuTable, ContextMenuDeferred,
    ContextMenuEvent, ContextMenuEventData, ContextMenuSpec, ContextMenuValue, MenuElementSize,
    PreviewConfig,
};
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, Callback, CopyProp,
    LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction, PointerEvents};
use nativeview_view::{
    component, table_effect, table_fn, use_controlled_signal, use_node_rect, use_node_ref,
    AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, TypedEventModifier, View, WhenModifier, WhenTableModifier,
};

use crate::focus::notify_focus_scope;
use crate::id::use_instance_id;
use crate::overlay::{use_close_latch, with_overlay_close};
#[cfg(feature = "overlays")]
use crate::positioning::{compute_overlay_position, Placement, PositionOptions, Rect, Size, Viewport};
use crate::presentation::{use_presentation_mode, PresentationCaps, PresentationPolicy};

use super::corridor::follow_focus;
use super::extras::{build_overlay_shell_mods, wrap_custom_stack};
use super::state::{
    capture_focus_scope, handle_menu_keydown, ContextMenuContext, MenuLevelContext,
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

#[cfg(feature = "web-html")]
pub(super) fn popover_semantics_modifier(open: CopyProp<bool>) -> ModifierList {
    use nativeview_web_html::{HtmlSemantics, PopoverMode};
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(move || open.get())),
        |tx, node, is_open: &bool| {
            tx.edit::<HtmlSemantics>(node)
                .popover(Some(PopoverMode::Auto))
                .data_nv_open(*is_open);
        },
    ))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn popover_semantics_modifier(_open: CopyProp<bool>) -> ModifierList {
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
    #[prop(default)] preferred_element_size: OptProp<MenuElementSize>,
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
    // `nv.context_menu` is both the native leaf and the native popup: the host's menu presenter.
    let resolve = move || {
        let key = Some(<nativeview_context_menu::ContextMenu as nativeview_store::NvTable>::DESC.key);
        use_presentation_mode(pres_copy.get(), PresentationCaps::declared_by_host(key, key))
    };
    let initial_mode = untrack(resolve);
    let presentation_sig = LocalSignal::new(initial_mode);
    create_effect(move || {
        let next = resolve();
        presentation_sig.set_if_changed(next);
    });

    let trigger_ref = use_node_ref();
    let trigger_rect = use_node_rect(trigger_ref);
    let preview_node = use_node_ref();
    let preview_rect = use_node_rect(preview_node);
    let backdrop_node = use_node_ref();
    let backdrop_rect = use_node_rect(backdrop_node);
    let content_ref = use_node_ref();
    let content_rect = use_node_rect(content_ref);

    provide_context(ContextMenuContext {
        open: open_sig,
        latch,
        disabled: disabled.into_copy(),
        presentation: presentation_sig,
        anchor_point: LocalSignal::new(None),
        pressed_rect: LocalSignal::new(None),
        spec: spec.into_copy(),
        deferred_prop: deferred.into_copy(),
        deferred_entries: LocalSignal::new((0, Vec::new())),
        deferred_handlers: Rc::new(RefCell::new(Vec::new())),
        preview_config: preview.into_copy(),
        preferred_element_size: preferred_element_size.into_copy(),
        trigger_ref,
        trigger_rect,
        preview_node,
        preview_rect,
        preview_count: LocalSignal::new(0),
        backdrop_node,
        backdrop_rect,
        preview_slot: LocalSignal::new(None),
        content_ref,
        content_rect,
        content_overlay_size: LocalSignal::new(None),
        content_viewport: LocalSignal::new(None),
        next_accessory_key: Rc::new(Cell::new(0)),
        accessories: LocalSignal::new(Vec::new()),
        dismiss_revision: LocalSignal::new(0),
        native_presenting: LocalSignal::new(false),
        content_id: format!("{base}-content"),
        trigger_id: LocalSignal::new(format!("{base}-trigger")),
        return_focus_id: LocalSignal::new(None),
        focus_scope: capture_focus_scope(),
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
/// opens the custom `OverlayLayer::Menu` on right-click / secondary-press (when `Custom`).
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
    let ctx_style = ctx.clone();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let resolved_trigger_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    if let (Some(c), Some(tid)) = (ctx.as_ref(), resolved_trigger_id.as_ref()) {
        let _ = c.trigger_id.try_set(tid.clone());
    }

    let mut mods = ModifierList::new();
    let trigger_ref = ctx.as_ref().map(|c| c.trigger_ref);
    if let Some(c) = ctx {
        let is_native = Prop::Derived(Box::new({
            let c = c.clone();
            move || c.is_native()
        }));
        let is_custom = Prop::Derived(Box::new({
            let c = c.clone();
            move || !c.is_native()
        }));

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
                    dismiss_revision: c_row.dismiss_revision.get(),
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
                        // Relative to the event's target: the trigger, unless a nested listener asked.
                        let on_trigger = untrack(|| c_open.trigger_ref.get()) == Some(ev.node());
                        let norm = ev.target_norm_x().zip(ev.target_norm_y()).filter(|_| on_trigger);
                        c_open.set_anchor((x, y), norm);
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
    if let Some(tref) = trigger_ref {
        node = node.node_ref(tref);
    }
    if ctx_style.is_some() || nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || {
            let style = nv_copy.get().unwrap_or_default();
            if ctx_style.as_ref().is_some_and(ContextMenuContext::replaces_trigger) { style.opacity(0.0) } else { style }
        });
    }
    node.child(children)
}

type ComputePosFn = Rc<dyn Fn(&ContextMenuContext) -> (f32, f32, Option<f32>, Option<f32>)>;

#[allow(clippy::too_many_arguments)]
fn build_menu_surface(
    ctx: Option<ContextMenuContext>,
    id_copy: CopyProp<Option<Cow<'static, str>>>,
    tid_copy: CopyProp<Option<Cow<'static, str>>>,
    class_copy: CopyProp<StyleSpec>,
    nv_copy: CopyProp<Option<TypedStyle>>,
    compute_pos: ComputePosFn,
    children: ChildrenFn,
    attach_overlay_directly: bool,
) -> AnyView {
    let level = MenuLevelContext::new(None);
    provide_context(level.clone());

    let mut mods = ModifierList::new();
    #[cfg(feature = "overlays")]
    {
        let lvl_move = level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerMove,
            listener: Rc::new(move |cx| {
                lvl_move.handle_panel_pointer_move(
                    crate::hover_corridor::PointerSample::from_event(cx.event()),
                );
            }),
        }));
    }
    mods.push(table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(-1))
            .roving_focus_group(true);
    }));
    let mut cid = None;
    let mut close_hook = None;

    if let Some(c) = ctx.as_ref() {
        if attach_overlay_directly {
            let (ov_mods, open_copy, on_close) = build_overlay_shell_mods(c);
            mods.extend_list(ov_mods);
            close_hook = Some((open_copy, on_close));
        }

        let lvl_rest = level.clone();
        mods.push(follow_focus(move || !lvl_rest.is_highlighted()));

        let lvl_key = level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                #[cfg(feature = "overlays")]
                lvl_key.handle_key_preempt();
                handle_menu_keydown(cx, &lvl_key, None);
            }),
        }));

        let c_anchor = c.clone();
        let pos_data = Rc::clone(&compute_pos);
        mods.extend_list(data_attrs_modifier(move || {
            let (px, py, _, _) = pos_data(&c_anchor);
            vec![
                ("x".to_owned(), format!("{px:.2}")),
                ("y".to_owned(), format!("{py:.2}")),
            ]
        }));

        let resolved_cid = untrack(|| id_copy.get())
            .map(Cow::into_owned)
            .unwrap_or_else(|| c.content_id.clone());

        // Focus active menu item (or menu surface) while open, and restore focus if unmounted.
        let lvl_focus = level.clone();
        let focus_cid = resolved_cid.clone();
        let focus_scope = c.focus_scope;
        create_effect(move || {
            let target = lvl_focus
                .roving
                .with(|r| r.active_id().map(str::to_owned))
                .unwrap_or_else(|| focus_cid.clone());
            if let Some(scope_sig) = focus_scope {
                let _ = scope_sig.try_write(|scope| {
                    scope.register(&target);
                    let _ = scope.focus(&target);
                });
            }
            notify_focus_scope(&target);
        });
        let c_cleanup = c.clone();
        on_cleanup(move || {
            if untrack(|| !c_cleanup.open.get()) {
                c_cleanup.restore_focus();
            }
        });

        cid = Some(resolved_cid);
    }

    let ctx_style = ctx.clone();
    let pos_style = Rc::clone(&compute_pos);
    let style_fn = move || {
        let mut st = nv_copy.get().unwrap_or_default();
        if let Some(c) = ctx_style.as_ref() {
            let (px, py, max_w, max_h) = pos_style(c);
            st = st.position_fixed().inset_left_px(px).inset_top_px(py);
            if !attach_overlay_directly {
                st = st.pointer_events(PointerEvents::Auto);
            }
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
    if let Some(c) = ctx.as_ref() {
        node = node.node_ref(c.content_ref);
    }
    if let Some(id) = cid {
        node = node.debug_id(id);
    }
    if let Some((open_copy, on_close)) = close_hook {
        node = with_overlay_close(node, open_copy, on_close);
    }
    let menu_view = AnyView::new(node.child(children.call()));
    if attach_overlay_directly {
        return menu_view;
    }
    match ctx {
        Some(c) => wrap_custom_stack(&c, &level, menu_view),
        None => menu_view,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_content(
    id: OptTextProp,
    test_id: OptTextProp,
    compute_pos: ComputePosFn,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: ChildrenFn,
) -> AnyView {
    let ctx = try_use_context::<ContextMenuContext>();
    let id_copy = id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();

    let is_open_plain = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref()
                .is_some_and(|c| !c.is_native() && c.open.get() && !c.has_custom_extras())
        }
    }));
    let is_open_stack = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref()
                .is_some_and(|c| !c.is_native() && c.open.get() && c.has_custom_extras())
        }
    }));

    let plain_show = Show::new(is_open_plain, {
        let ctx = ctx.clone();
        let compute_pos = Rc::clone(&compute_pos);
        let children = children.clone();
        move || {
            build_menu_surface(
                ctx.clone(),
                id_copy,
                tid_copy,
                class_copy,
                nv_copy,
                Rc::clone(&compute_pos),
                children.clone(),
                true,
            )
        }
    });
    let stack_show = Show::new(is_open_stack, move || {
        build_menu_surface(
            ctx.clone(),
            id_copy,
            tid_copy,
            class_copy,
            nv_copy,
            Rc::clone(&compute_pos),
            children.clone(),
            false,
        )
    });
    let show_view = (plain_show, stack_show);

    if with.is_empty() {
        AnyView::new(show_view)
    } else {
        // Mount caller `with` modifiers on a persistent out-of-flow wrapper so close/reopen cycles
        // never drop caller-attached listeners or tables.
        AnyView::new(
            Node::new()
                .data_slot("context-menu-content-host")
                .style(TypedStyle::new().position_absolute())
                .with(with)
                .child(show_view),
        )
    }
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with Web `popover="auto"` top-layer semantics, pointer `(x, y)` anchoring,
/// roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`), and submenu coordination.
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
    if let Some(c) = try_use_context::<ContextMenuContext>() {
        let c_sync = c.clone();
        create_effect(move || {
            let sz = overlay_size.get().map(|s| (s.width, s.height));
            let vp = viewport.get().map(|v| (v.width, v.height));
            let _ = c_sync.content_overlay_size.try_set(sz);
            let _ = c_sync.content_viewport.try_set(vp);
        });
    }
    let compute_pos: ComputePosFn = Rc::new(move |c: &ContextMenuContext| {
        let has_extras = c.has_custom_extras();
        if !has_extras
            && let Some((x, y)) = c.anchor_point.get()
            && let Some(vp) = viewport.get()
        {
            let opts = position_options.get().unwrap_or_else(|| {
                PositionOptions::new(Placement::BottomStart).with_offset(0.0)
            });
            let sz = overlay_size.get().unwrap_or_else(|| Size::new(200.0, 160.0));
            let pos = compute_overlay_position(Rect::new(x, y, 0.0, 0.0), sz, vp, &opts);
            return (pos.x, pos.y, pos.max_width, pos.max_height);
        }
        let layout = c.compute_custom_layout();
        (layout.menu.x, layout.menu.y, None, None)
    });
    build_content(id, test_id, compute_pos, class, nv_style, with, children)
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with Web `popover="auto"` top-layer semantics, pointer `(x, y)` anchoring,
/// roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`), and submenu coordination.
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
    let compute_pos: ComputePosFn = Rc::new(|c: &ContextMenuContext| {
        let layout = c.compute_custom_layout();
        (layout.menu.x, layout.menu.y, None, None)
    });
    build_content(id, test_id, compute_pos, class, nv_style, with, children)
}
