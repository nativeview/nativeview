//! Core structural compound components (`Root`, `Trigger`, `Content`) wired to
//! `nv.context_menu` + `PresentationPolicy`.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::{
    ContextMenu as ContextMenuTable, ContextMenuDeferred, ContextMenuEvent, ContextMenuEventData,
    ContextMenuSpec, ContextMenuValue, MenuElementSize, PreviewConfig, decode_context_menu_event,
};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TypedEventModifier, View,
    WhenModifier, WhenTableModifier, component, table_effect, use_controlled_signal, use_node_rect,
    use_node_ref,
};

use crate::id::use_instance_id;
use crate::overlay::use_close_latch;
use crate::presentation::{PresentationCaps, PresentationPolicy, use_presentation_mode};

use super::state::{ContextMenuContext, capture_focus_scope};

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
pub(super) fn popover_semantics_modifier(
    mounted: CopyProp<bool>,
    logical_open: CopyProp<bool>,
) -> ModifierList {
    use nativeview_web_html::{HtmlSemantics, PopoverMode};
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(move || (mounted.get(), logical_open.get()))),
        |tx, node, &(is_mounted, is_open): &(bool, bool)| {
            let mode = if is_mounted && !is_open {
                PopoverMode::Manual
            } else {
                PopoverMode::Auto
            };
            tx.edit::<HtmlSemantics>(node)
                .popover(Some(mode))
                .data_nv_open(is_mounted);
        },
    ))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn popover_semantics_modifier(_: CopyProp<bool>, _: CopyProp<bool>) -> ModifierList {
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
    let open_copy = CopyProp::from_derived(move || open_sig.get());
    let latch = use_close_latch(open_copy);
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-context-menu", explicit.as_deref());

    let pres_copy = presentation.into_copy();
    // `nv.context_menu` is both the native leaf and the native popup: the host's menu presenter.
    let resolve = move || {
        let key =
            Some(<nativeview_context_menu::ContextMenu as nativeview_store::NvTable>::DESC.key);
        use_presentation_mode(
            pres_copy.get(),
            PresentationCaps::declared_by_host(key, key),
        )
    };
    let initial_mode = untrack(resolve);
    let presentation_sig = LocalSignal::new(initial_mode);
    create_effect(move || {
        let next = resolve();
        presentation_sig.set_if_changed(next);
    });

    let (trigger_ref, preview_node, backdrop_node, content_ref) = (
        use_node_ref(),
        use_node_ref(),
        use_node_ref(),
        use_node_ref(),
    );
    let (trigger_rect, preview_rect, backdrop_rect, content_rect) = (
        use_node_rect(trigger_ref),
        use_node_rect(preview_node),
        use_node_rect(backdrop_node),
        use_node_rect(content_ref),
    );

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
                native_mods.push(table_effect(
                    row_prop,
                    |tx, node, val: &ContextMenuValue| {
                        val.write(tx, node);
                    },
                ));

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
                        let norm = ev
                            .target_norm_x()
                            .zip(ev.target_norm_y())
                            .filter(|_| on_trigger);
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
            if ctx_style
                .as_ref()
                .is_some_and(ContextMenuContext::replaces_trigger)
            {
                style.opacity(0.0)
            } else {
                style
            }
        });
    }
    node.child(children)
}
