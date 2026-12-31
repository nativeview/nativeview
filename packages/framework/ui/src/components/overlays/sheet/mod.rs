//! Unified edge-anchored [`Sheet`] (`Bottom`, `Top`, `Leading`, `Trailing` with RTL resolution),
//! interactive spring physics, drag-to-dismiss with velocity projection & rubber-banding,
//! inner-scroll handoff, [`SheetPresenter`] scale/corner-rounding/dim/blur scrubbing,
//! `SheetVariant::Glass` (`nv.glass`), `FocusTrap`, single close-request path, and reduced motion.

/// Docked-sheet anchor and morphing integration (`SheetDock`, `SheetDockHandle`, `use_sheet_dock`).
pub mod dock;
/// Sheet viewport geometry, safe-area edge masking, and style resolution helpers.
pub mod parts;

use std::borrow::Cow;
use std::rc::Rc;

use crate::theme::SpringSpec;
use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{HostToolkit, use_trait};
pub use nativeview_primitives::sheet::{
    DragHandoff, KeyedSettledRect, PresenterEffectConfig, PresenterTransform,
    SHEET_SCROLLBAR_GUTTER_BASE_PX, SheetCloseKind, SheetConfig, SheetCornerResolutionInput,
    SheetDetent, SheetDockRect, SheetEdge, SheetGeometryStyle, SheetHost, SheetLifecycleState,
    SheetMorphFrame, SheetObstructionContext, SheetObstructionProvider, SheetPresenter,
    SheetPresenterContext, SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken,
    adjust_safe_area_for_inset, drawer_spring, floating_edge_margins, resolve_sheet_corners,
    resolve_strict_concentric_sheet_corners, sheet_scrollbar_gutter_px, try_use_sheet_obstruction,
    use_sheet_obstruction_height, use_sheet_obstruction_signal, use_sheet_presenter,
};
use nativeview_reactive::{
    Callback, LocalSignal, Memo, StoredValue, Task, create_effect, on_cleanup, untrack,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
pub use nativeview_tables::tables::HeroTransitionMode;
use nativeview_tables::tables::{AriaRole, Display};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
    component, use_node_rect_when, use_node_ref,
};

pub use crate::parts::sheet::metrics::{SheetDockMetrics, build_dock_drag_pan};
use self::dock::morph::{
    build_dock_preview_layer, register_dock_drag_handler, sheet_destination_mod,
    spawn_sheet_anim_loop, sync_sheet_open_state, sync_sheet_presenter, watch_dock_minimize,
    watch_sheet_config_sync,
};
pub use self::dock::{
    SheetDock, SheetDockHandle, host_supports_native_docked_sheet, use_sheet_dock,
};
use crate::parts::sheet::chrome::{
    build_sheet_body_column, build_sheet_content_node, build_sheet_handles, build_sheet_header,
    build_sheet_morph_memo,
};
pub use crate::parts::sheet::floating::{host_realizes_glass, sheet_safe_area_insets};
use crate::parts::sheet::lifecycle::{
    build_sheet_outcome_handlers, handle_sheet_tab_key, init_sheet_state,
    register_sheet_panel_cleanup, sync_focus_on_close_in_store, sync_focus_on_open_in_store,
    use_sheet_focus_trap, watch_sheet_bounds_sync,
};
use nativeview_primitives::LiveFocusTrapSync;

use self::parts::{
    build_body_pan, build_sheet_overlay_mods, resolve_layout_dir, resolve_sheet_root_style,
    sync_sheet_obstruction, watch_active_detent,
};
use crate::components::layout::safe_area::SafeAreaEdges;
use crate::components::overlays::dialog::focus_stays_on_dialog;
use crate::parts::{InteractionProps, use_instance_id, use_modal_close_latch_when};
pub use crate::recipes::{SheetDockRecipe, SheetDockRecipeProps, SheetDockSlots};
use crate::recipes::{
    SheetRecipe, SheetRecipeProps, SheetSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::use_theme;

/// Visual surface style for [`Sheet`] and [`crate::BottomSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetVariant {
    /// Standard popover sheet surface (default; automatically upgrades to Liquid Glass when
    /// `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Translucent Liquid Glass sheet (`nv.glass`) over backdrop content.
    Glass,
}

nativeview_abi::impl_variant_cases!(SheetVariant => Surface, Glass);

/// Unified edge-anchored modal sheet (`Bottom`, `Top`, `Leading`, `Trailing`) with spring physics,
/// multi-detent / `FitContent` / `Px` / `Fraction` sizing, drag-to-dismiss with rubber-banding &
/// scroll handoff, 1:1 [`SheetPresenter`] scale/corner-rounding/dim/blur scrubbing,
/// `SheetVariant::Glass`, `FocusTrap`, single close-request routing, and reduced motion.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sheet(
    open: Prop<bool>,
    #[prop(default)] edge: Prop<SheetEdge>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] variant: Prop<SheetVariant>,
    #[prop(default)] floating: Prop<bool>,
    #[prop(default)] inset_px: OptProp<f32>,
    #[prop(default = true)] under_toolbar: Prop<bool>,
    #[prop(default)] detents: Prop<Vec<SheetDetent>>,
    #[prop(default = 0)] initial_detent: Prop<usize>,
    /// Optional controlled detent index; updating while open smoothly snaps to that detent.
    #[prop(default)] active_detent: OptProp<usize>,
    #[prop(default = 300.0)] width_px: Prop<f32>,
    /// Optional bottom offset in logical px lifting a `Bottom` sheet clear of a persistent bottom bar.
    #[prop(default = 0.0)] bottom_offset_px: Prop<f32>,
    #[prop(default)] viewport_extent: OptProp<f32>,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] spring: OptProp<SpringSpec>,
    #[prop(default = true)] draggable: Prop<bool>,
    #[prop(default)] show_handle: OptProp<bool>,
    #[prop(default = true)] modal: Prop<bool>,
    #[prop(default = true)] dismissible: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default = SafeAreaEdges::ALL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] close_label: OptTextProp,
    #[prop(default)] close_accessibility_label: OptTextProp,
    #[prop(default)] close_test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option)] dock: Option<SheetDockHandle>,
    #[prop(optional, strip_option)] dock_preview: Option<ChildrenFn>,
    #[prop(optional, strip_option)] footer: Option<ChildrenFn>,
    #[prop(default)] transition_mode: Prop<HeroTransitionMode>,
    #[prop(optional, strip_option, into)] on_dock: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_detent_change: Option<Callback<SheetDetent>>,
    #[prop(optional, strip_option, into)] on_progress: Option<Callback<f32>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SheetSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let (open_copy, edge_copy, dir_copy, variant_copy) = (open.into_copy(), edge.into_copy(), direction.into_copy(), variant.into_copy());
    let (detents_copy, initial_detent_copy, active_detent_copy, width_copy, bottom_offset_copy, vp_override_copy) = (
        detents.into_copy(),
        initial_detent.into_copy(),
        active_detent.into_copy(),
        width_px.into_copy(),
        bottom_offset_px.into_copy(),
        viewport_extent.into_copy(),
    );
    let (presenter_eff_copy, spring_copy, draggable_copy, show_handle_copy) = (presenter_effect.into_copy(), spring.into_copy(), draggable.into_copy(), show_handle.into_copy());
    let (modal_copy, dismissible_copy, close_esc_copy, close_bd_copy) = (modal.into_copy(), dismissible.into_copy(), close_on_escape.into_copy(), close_on_backdrop.into_copy());
    let (safe_area_copy, title_copy, close_copy, close_a11y_copy) = (safe_area.into_copy(), title.into_copy(), close_label.into_copy(), close_accessibility_label.into_copy());
    let (a11y_copy, prev_focus_copy, mode_copy) = (accessibility_label.into_copy(), previous_focus.into_copy(), transition_mode.into_copy());
    let (class_copy, nv_style_copy) = (class.into_copy(), nv_style.into_copy());
    let (floating_copy, inset_copy, under_toolbar_copy) = (floating.into_copy(), inset_px.into_copy(), under_toolbar.into_copy());
    let recipe_theme = try_use_recipe_theme();
    let SheetSlots { root: slot_root, handle: slot_handle, handle_bar: slot_handle_bar, header: slot_header, title: slot_title, close: slot_close, close_label: slot_close_label, content: slot_content, footer: slot_footer } = slots;

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let close_tid_init = untrack(|| close_test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-sheet", tid_init.as_deref());
    let dialog_id = id_init.as_deref().filter(|s| !s.is_empty()).unwrap_or(&base_id).to_owned();
    let (title_id_str, handle_id, scroll_id) = (
        format!("{base_id}-title"),
        format!("{base_id}-handle"),
        format!("{base_id}-scroll"),
    );
    let resolved_close_tid = close_tid_init.unwrap_or_else(|| format!("{base_id}-close"));

    let presenter = use_sheet_presenter();
    let presenter_token = StoredValue::new(Option::<SheetToken>::None);
    let obstruction = try_use_sheet_obstruction();
    let obstruction_token = StoredValue::new(Option::<SheetToken>::None);
    let anim_task = StoredValue::new(Option::<Task>::None);
    let inner_scroll = StoredValue::new(0.0f32);
    let closed_by_native = StoredValue::new(false);
    let dialog_resync_nonce = LocalSignal::new(0u32);
    let panel_ref = use_node_ref();
    let panel_rect = use_node_rect_when(panel_ref, move || open_copy.get());
    let settled_open_rect = LocalSignal::new(Option::<KeyedSettledRect>::None);

    let use_native_docked = move || {
        modal_copy.get()
            && edge_copy.get() == SheetEdge::Bottom
            && dock.is_some_and(|d| d.uses_native_transition(mode_copy.get()))
    };

    let start_detent_copy = Prop::Derived(Box::new(move || {
        active_detent_copy.get().unwrap_or_else(|| initial_detent_copy.get())
    }))
    .into_copy();
    let state = init_sheet_state(
        open_copy, edge_copy, dir_copy, detents_copy, start_detent_copy, width_copy,
        vp_override_copy, floating_copy, inset_copy, under_toolbar_copy, safe_area_copy,
        dismissible_copy, spring_copy, dock,
    );

    let sync_presenter = move || {
        let is_modal = untrack(|| modal_copy.get());
        if !is_modal
            && let Some(p) = presenter
            && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
        {
            p.unregister(tok, false);
        }
        let side = untrack(|| edge_copy.get().resolve(resolve_layout_dir(dir_copy.get())));
        let native_dk = untrack(use_native_docked);
        sync_sheet_presenter(
            state, dock, native_dk, is_modal.then_some(presenter).flatten(),
            presenter_token, side, untrack(|| presenter_eff_copy.get()), on_progress,
        );
        sync_sheet_obstruction(state, obstruction, obstruction_token, native_dk);
    };

    if untrack(|| open_copy.get()) {
        sync_presenter();
    }

    on_cleanup(move || {
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() { t.cancel(); }
        if let Some(dk) = dock { dk.set_source_hidden(false); }
        if let Some(p) = presenter && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten() {
            p.unregister(tok, true);
        }
        if let Some(obs) = obstruction && let Some(tok) = obstruction_token.try_write(Option::take).ok().flatten() {
            obs.unregister(tok);
        }
    });

    let ensure_anim_loop = move || spawn_sheet_anim_loop(state, anim_task, sync_presenter);
    watch_active_detent(active_detent_copy, open_copy, state, use_native_docked, sync_presenter, ensure_anim_loop);

    watch_sheet_config_sync(
        edge_copy,
        dir_copy,
        floating_copy,
        inset_copy,
        width_copy,
        vp_override_copy,
        dismissible_copy,
        spring_copy,
        mode_copy,
        open_copy,
        detents_copy,
        dock,
        panel_rect,
        settled_open_rect,
        state,
        use_native_docked,
    );

    watch_sheet_bounds_sync(
        edge_copy,
        dir_copy,
        width_copy,
        detents_copy,
        floating_copy,
        inset_copy,
        under_toolbar_copy,
        safe_area_copy,
        state,
    );

    create_effect(move || {
        let _native = use_native_docked();
        if untrack(|| open_copy.get()) {
            sync_presenter();
        }
    });

    let (trap, cleanup, focus_scope) = use_sheet_focus_trap(on_focus_change);
    let latch = use_modal_close_latch_when(open_copy, modal_copy, move |is_open| {
        sync_sheet_open_state(
            is_open,
            initial_detent_copy,
            dock,
            presenter,
            presenter_token,
            inner_scroll,
            closed_by_native,
            state,
            use_native_docked,
            sync_presenter,
            ensure_anim_loop,
        );
    });

    // Reactively reconcile presenter scale when `modal` toggles while open (`LiveFocusTrapSync`
    // handles activating/deactivating the live `NodeStore` focus trap via `trap_active`).
    create_effect(move || {
        let _is_modal = modal_copy.get();
        if untrack(|| open_copy.get()) {
            sync_presenter();
        }
    });

    let (dismiss, trigger_dock, apply_outcome) = build_sheet_outcome_handlers(
        open_copy,
        prev_focus_copy,
        dock,
        state,
        closed_by_native,
        dialog_resync_nonce,
        trap,
        &cleanup,
        latch,
        on_open_change,
        on_close,
        on_dock,
        on_detent_change,
        use_native_docked,
        sync_presenter,
        ensure_anim_loop,
    );

    watch_dock_minimize(
        dock,
        open_copy,
        state,
        use_native_docked,
        sync_presenter,
        ensure_anim_loop,
        trigger_dock,
    );

    register_dock_drag_handler(
        dock,
        dir_copy,
        initial_detent_copy,
        draggable_copy,
        state,
        use_native_docked,
        sync_presenter,
        apply_outcome,
    );

    let is_dragging = Memo::new(move || state.with(|s| s.is_dragging()));
    let wants_glass = move || {
        let v = variant_copy.get();
        v == SheetVariant::Glass
            || (v == SheetVariant::Surface && use_theme().prefers_glass_chrome())
    };
    let native_glass = move || wants_glass() && host_realizes_glass();
    let frosted_fallback = move || wants_glass() && !host_realizes_glass();
    let resolve_sheet = move || {
        let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
        let props = SheetRecipeProps {
            side,
            floating: floating_copy.get(),
            dragging: is_dragging.get(),
            glass: native_glass(),
            glass_fallback: frosted_fallback(),
            native_chrome: use_native_docked(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_sheet(&props)),
            None => SheetRecipe.resolve_slots(&props),
        }
    };

    let is_mounted = Prop::Derived(Box::new(move || {
        open_copy.get() || state.with(|s| s.is_mounted())
    }));

    let sheet_show = Show::new(is_mounted, move || {
        let (dlg_id, b_id, h_id, c_tid) = (
            dialog_id.clone(),
            base_id.clone(),
            handle_id.clone(),
            resolved_close_tid.clone(),
        );
        let (tid_str, tid_for_aria, sc_id) = (
            title_id_str.clone(),
            title_id_str.clone(),
            scroll_id.clone(),
        );
        let (cleanup_key, children, dock_preview, footer_opt) = (
            Rc::clone(&cleanup),
            children.clone(),
            dock_preview.clone(),
            footer.clone(),
        );

        let morph_memo = build_sheet_morph_memo(
            state,
            dock,
            edge_copy,
            dir_copy,
            floating_copy,
            inset_copy,
            settled_open_rect,
            use_native_docked,
        );
        let current_morph = move || morph_memo.get();

        let mut root_mods = build_sheet_overlay_mods(
            open_copy,
            modal_copy,
            dismissible_copy,
            close_bd_copy,
            close_esc_copy,
            edge_copy,
            dir_copy,
            prev_focus_copy,
            presenter_eff_copy,
            presenter,
            state,
            dialog_resync_nonce,
            use_native_docked,
            current_morph,
        );

        let handle_opacity = move || {
            current_morph()
                .filter(|m| m.frame.morphing)
                .map(|m| m.frame.content_opacity)
        };
        // Whether the current drag was started by (and is driven from) the panel body.
        let body_owned = StoredValue::new(false);
        let (leading_handle, trailing_handle) = build_sheet_handles(
            h_id,
            edge_copy,
            dir_copy,
            show_handle_copy,
            draggable_copy,
            state,
            body_owned,
            use_native_docked,
            slot_handle.clone(),
            slot_handle_bar.clone(),
            resolve_sheet,
            sync_presenter,
            apply_outcome,
            handle_opacity,
        );

        let header_view = build_sheet_header(
            tid_str,
            c_tid,
            title_copy,
            close_copy,
            close_a11y_copy,
            slot_header.clone(),
            slot_title.clone(),
            slot_close.clone(),
            slot_close_label.clone(),
            resolve_sheet,
            dismiss,
        );

        let sheet_style = move || {
            let e = edge_copy.get();
            let has_handle = show_handle_copy.get().unwrap_or_else(|| e.is_vertical());
            resolve_sheet_root_style(
                e,
                resolve_layout_dir(dir_copy.get()),
                safe_area_copy.get(),
                floating_copy.get(),
                inset_copy.get(),
                bottom_offset_copy.get(),
                under_toolbar_copy.get(),
                use_native_docked(),
                has_handle,
                state,
                nv_style_copy.get().as_ref(),
                current_morph(),
            )
        };

        let body_pan = build_body_pan(
            draggable_copy,
            dir_copy,
            inner_scroll,
            state,
            body_owned,
            use_native_docked,
            sync_presenter,
            ensure_anim_loop,
            apply_outcome,
        );

        let (sr, scontent) = (slot_root.clone(), slot_content.clone());
        root_mods.push(sheet_destination_mod(
            dock, edge_copy, modal_copy, mode_copy,
        ));
        root_mods.push(body_pan);
        root_mods.push(crate::parts::glass_continuous_mod(native_glass));

        let content_node = build_sheet_content_node(
            sc_id,
            edge_copy,
            dir_copy,
            safe_area_copy,
            inner_scroll,
            scontent,
            resolve_sheet,
            children,
        );

        let body_column = build_sheet_body_column(
            header_view,
            content_node,
            footer_opt,
            edge_copy,
            dir_copy,
            floating_copy,
            inset_copy,
            under_toolbar_copy,
            safe_area_copy,
            slot_footer.clone(),
            resolve_sheet,
            current_morph,
        );

        let dock_preview_layer = build_dock_preview_layer(dock_preview, move || {
            current_morph()
                .filter(|m| m.frame.morphing)
                .map_or(0.0, |m| m.frame.dock_preview_opacity)
        });

        register_sheet_panel_cleanup(trap, Rc::clone(&cleanup), focus_scope);
        let trap_active =
            Prop::Derived(Box::new(move || open_copy.get() && modal_copy.get())).into_copy();
        let cleanup_sync = Rc::clone(&cleanup);
        let focus_sync =
            LiveFocusTrapSync::new(trap_active, panel_ref, move |store, root, active| {
                if active {
                    sync_focus_on_open_in_store(
                        store,
                        root,
                        trap,
                        &cleanup_sync,
                        prev_focus_copy,
                        on_focus_change,
                    );
                } else {
                    sync_focus_on_close_in_store(
                        store,
                        trap,
                        &cleanup_sync,
                        prev_focus_copy,
                        on_focus_change,
                    );
                }
            });
        let mut panel = Node::new()
            .node_ref(panel_ref)
            .debug_id(dlg_id)
            .test_id(b_id)
            .data_slot("sheet")
            .with(root_mods)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Dialog)
                    .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                    .modal(move || modal_copy.get())
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    })))
                    .controls(OptTextProp::Derived(Box::new(move || {
                        trap.with(|t| t.active_dom_id().map(|s| Cow::Owned(s.to_owned())))
                    }))),
            )
            .with(
                InteractionProps::new()
                    .focusable(true)
                    .tab_index(-1i16)
                    .autofocus(move || modal_copy.get() && focus_stays_on_dialog()),
            )
            .class(move || merge_slot_and_class(resolve_sheet().root, sr.clone(), class_copy.get()))
            .style(sheet_style)
            .on_press(move |cx| cx.stop_propagation())
            .on_custom("dock", move |_| {
                closed_by_native.set(true);
                let _ = trigger_dock.try_call(());
            })
            .on_custom("close", move |_| {
                let has_dock = dock.is_some_and(|dk| untrack(|| dk.is_mounted()));
                if has_dock {
                    let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
                    let animate = is_live && !untrack(use_native_docked);
                    state.with_mut(|s| s.dock(animate, 0.0));
                    sync_presenter();
                    if animate {
                        dialog_resync_nonce.with_mut(|n| *n = n.wrapping_add(1));
                        ensure_anim_loop();
                    }
                    let _ = trigger_dock.try_call(());
                } else if untrack(|| dismissible_copy.get()) {
                    closed_by_native.set(true);
                    let _ = dismiss.try_call(());
                } else {
                    dialog_resync_nonce.with_mut(|n| *n = n.wrapping_add(1));
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if !latch.is_open() {
                    return;
                }
                let ev = cx.event();
                if ev.key() == "Tab"
                    && untrack(|| modal_copy.get())
                    && handle_sheet_tab_key(
                        cx.store(),
                        cx.current_target(),
                        Some(cx.target()),
                        ev.shift(),
                        trap,
                        &cleanup_key,
                        on_focus_change,
                    )
                {
                    cx.stop_propagation();
                }
            })
            .child(leading_handle)
            .child(body_column)
            .child(trailing_handle)
            .child(focus_sync);
        if let Some(preview) = dock_preview_layer {
            panel = panel.child(preview);
        }
        panel
    });

    if with.is_empty() {
        AnyView::new(sheet_show)
    } else {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(sheet_show),
        )
    }
}

#[cfg(all(test, feature = "web-html"))]
mod tests;
