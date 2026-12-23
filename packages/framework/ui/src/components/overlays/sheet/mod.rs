//! Unified edge-anchored [`Sheet`] (`Bottom`, `Top`, `Leading`, `Trailing` with RTL resolution),
//! interactive spring physics, drag-to-dismiss with velocity projection & rubber-banding,
//! inner-scroll handoff, [`SheetPresenter`] scale/corner-rounding/dim/blur scrubbing,
//! `SheetVariant::Glass` (`nv.glass`), `FocusTrap`, single close-request path, and reduced motion.

mod dock;
mod dock_metrics;
mod dock_morph;
mod parts;

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{use_trait, HostToolkit, ReducedMotion};
use nativeview_physics::SpringSpec;
pub use nativeview_primitives::sheet::{
    use_sheet_presenter, DragHandoff, PresenterEffectConfig, PresenterTransform, SheetCloseKind,
    SheetConfig, SheetDetent, SheetDockRect, SheetEdge, SheetHost, SheetLifecycleState,
    SheetMorphFrame, SheetPresenter, SheetPresenterContext, SheetPresenterState, SheetSnapOutcome,
    SheetState, SheetToken,
};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, Callback, LocalSignal, StoredValue, Task,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
pub use nativeview_tables::tables::HeroTransitionMode;
use nativeview_tables::tables::{AriaRole, Display, ScrollAxes};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, use_node_rect, use_node_ref, AnyView, AriaProps, ChildrenFn, ModifierList, Node,
    OptProp, OptTextProp, Prop, ScrollProps, Show, TraitValueScope, View,
};

pub use self::dock::{host_supports_native_docked_sheet, use_sheet_dock, SheetDock, SheetDockHandle};
pub use self::dock_metrics::SheetDockMetrics;
use self::dock_morph::{
    build_dock_preview_layer, eval_sheet_morph, register_dock_drag_handler, sheet_destination_mod,
    spawn_sheet_anim_loop, sync_sheet_presenter, watch_dock_minimize, watch_sheet_config_sync,
};

use self::parts::{
    build_body_pan, build_sheet_handles, build_sheet_header, build_sheet_overlay_mods,
    live_viewport_extent, resolve_detents, resolve_layout_dir, resolve_sheet_root_style,
    safe_edges_for_side, sync_focus_on_open, use_sheet_focus_trap,
};
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::focus::{notify_focus_scope, FocusTrapAction};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SheetRecipe, SheetRecipeProps, SheetSlots,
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
    #[prop(default)] detents: Prop<Vec<SheetDetent>>,
    #[prop(default = 0)] initial_detent: Prop<usize>,
    #[prop(default = 300.0)] width_px: Prop<f32>,
    #[prop(default)] viewport_extent: OptProp<f32>,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] spring: OptProp<SpringSpec>,
    #[prop(default = true)] draggable: Prop<bool>,
    #[prop(default)] show_handle: OptProp<bool>,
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
    #[prop(default)] focusable_ids: Prop<Vec<String>>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option)] dock: Option<SheetDockHandle>,
    #[prop(optional, strip_option)] dock_preview: Option<ChildrenFn>,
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
    let open_copy = open.into_copy();
    let edge_copy = edge.into_copy();
    let dir_copy = direction.into_copy();
    let variant_copy = variant.into_copy();
    let detents_copy = detents.into_copy();
    let initial_detent_copy = initial_detent.into_copy();
    let width_copy = width_px.into_copy();
    let vp_override_copy = viewport_extent.into_copy();
    let presenter_eff_copy = presenter_effect.into_copy();
    let spring_copy = spring.into_copy();
    let draggable_copy = draggable.into_copy();
    let show_handle_copy = show_handle.into_copy();
    let dismissible_copy = dismissible.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let title_copy = title.into_copy();
    let close_copy = close_label.into_copy();
    let close_a11y_copy = close_accessibility_label.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let focusable_copy = focusable_ids.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let mode_copy = transition_mode.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SheetSlots {
        root: slot_root, handle: slot_handle, handle_bar: slot_handle_bar, header: slot_header,
        title: slot_title, close: slot_close, close_label: slot_close_label, content: slot_content,
    } = slots;

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let close_tid_init = untrack(|| close_test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-sheet", tid_init.as_deref());
    let dialog_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let title_id_str = format!("{base_id}-title");
    let handle_id = format!("{base_id}-handle");
    let scroll_id = format!("{base_id}-scroll");
    let resolved_close_tid = close_tid_init.unwrap_or_else(|| format!("{base_id}-close"));

    let presenter = use_sheet_presenter();
    let presenter_token = StoredValue::new(Option::<SheetToken>::None);
    let anim_task = StoredValue::new(Option::<Task>::None);
    let inner_scroll = StoredValue::new(0.0f32);
    let closed_by_native = StoredValue::new(false);
    let last_drag_snap_ms = StoredValue::new(f64::NEG_INFINITY);
    let panel_ref = use_node_ref();
    let panel_rect = use_node_rect(panel_ref);
    let settled_open_rect = LocalSignal::new(Option::<SheetDockRect>::None);

    let use_native_docked = move || {
        edge_copy.get() == SheetEdge::Bottom
            && dock.is_some_and(|d| d.uses_native_transition(mode_copy.get()))
    };

    let state = LocalSignal::new(untrack(|| {
        let e = edge_copy.get();
        let d = resolve_detents(e, &detents_copy.get(), width_copy.get());
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let mut st = SheetState::new(e, &d, initial_detent_copy.get(), vp)
            .with_dismissible(dismissible_copy.get())
            .with_dockable(dock.is_some_and(|dk| dk.is_mounted()))
            .with_reduced_motion(use_trait::<ReducedMotion>())
            .with_open_immediate(open_copy.get());
        if let Some(sp) = spring_copy.get() {
            st = st.with_spring(sp);
        }
        st
    }));

    let sync_presenter = move || {
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let side = untrack(|| edge_copy.get().resolve(dir));
        let eff = untrack(|| presenter_eff_copy.get());
        sync_sheet_presenter(
            state,
            dock,
            untrack(use_native_docked),
            presenter,
            presenter_token,
            side,
            eff,
            on_progress,
        );
    };

    if untrack(|| open_copy.get()) {
        sync_presenter();
    }

    on_cleanup(move || {
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
        if let Some(dk) = dock {
            dk.set_source_hidden(false);
        }
        if let Some(p) = presenter
            && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
        {
            p.unregister(tok, true);
        }
    });

    let ensure_anim_loop = move || spawn_sheet_anim_loop(state, anim_task, sync_presenter);

    watch_sheet_config_sync(
        edge_copy,
        dir_copy,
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

    create_effect(move || {
        let _native = use_native_docked();
        if untrack(|| open_copy.get()) {
            sync_presenter();
        }
    });

    let (trap, cleanup) = use_sheet_focus_trap(focusable_copy);
    let cleanup_tr = Rc::clone(&cleanup);
    let latch = use_modal_close_latch_with(open_copy, move |is_open| {
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let native_dk = untrack(use_native_docked);
        sync_focus_on_open(is_open, trap, &cleanup_tr, prev_focus_copy, on_focus_change);
        if is_open {
            closed_by_native.set(false);
            let init_idx = untrack(|| initial_detent_copy.get());
            let from_dock = dock.is_some_and(|dk| untrack(|| dk.is_docked()));
            if let Some(dk) = dock {
                dk.set_docked(false);
            }
            let engaged = state.with_untracked(|s| {
                s.is_open()
                    && (s.is_dragging()
                        || s.lifecycle() == SheetLifecycleState::Opening
                        || s.progress() >= 0.99)
            });
            let animate_open = is_live && !native_dk;
            if !engaged {
                state.with_mut(|s| {
                    if from_dock {
                        s.open_from_dock(init_idx, animate_open);
                    } else {
                        s.open_at(init_idx, animate_open);
                    }
                });
                inner_scroll.set(0.0);
            }
            sync_presenter();
            if animate_open {
                ensure_anim_loop();
            }
        } else {
            let is_web = untrack(|| use_trait::<HostToolkit>() == HostToolkit::WebDom);
            let native_closed = closed_by_native.get();
            let animate_close = is_live && !native_dk && !(is_web && native_closed);
            if !animate_close {
                if let Some(p) = presenter
                    && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
                {
                    p.unregister(tok, is_live && !native_dk && native_closed);
                }
                state.with_mut(|s| s.close(false, 0.0));
                sync_presenter();
            } else {
                state.with_mut(|s| {
                    if s.is_mounted() && s.lifecycle() != SheetLifecycleState::Closing {
                        s.close(true, 0.0);
                    }
                });
                sync_presenter();
                ensure_anim_loop();
            }
        }
    });

    let restore_if_still_open = move || {
        if !untrack(|| open_copy.get()) {
            return;
        }
        if let Some(dk) = dock {
            dk.set_docked(false);
        }
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let animate = is_live && !untrack(use_native_docked);
        state.with_mut(|s| {
            let idx = s.active_index();
            s.open_at(idx, animate);
        });
        sync_presenter();
        if animate {
            ensure_anim_loop();
        }
    };

    let dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        if let Some(dk) = dock {
            dk.set_docked(false);
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    let trigger_dock = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        if let Some(dk) = dock {
            dk.set_docked(true);
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_dock.or(on_close) {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    watch_dock_minimize(
        dock,
        open_copy,
        state,
        use_native_docked,
        sync_presenter,
        ensure_anim_loop,
        trigger_dock,
    );

    let apply_outcome = Callback::new(move |outcome: SheetSnapOutcome| match outcome {
        SheetSnapOutcome::Snapped { detent, .. } => {
            last_drag_snap_ms.set(nativeview_timer::now_ms());
            if let Some(dk) = dock {
                dk.set_docked(false);
            }
            sync_presenter();
            ensure_anim_loop();
            if !untrack(|| open_copy.get())
                && let Some(handler) = on_open_change
            {
                let _ = handler.try_call(true);
            }
            if let Some(handler) = on_detent_change {
                let _ = handler.try_call(detent);
            }
        }
        SheetSnapOutcome::Dismissed => {
            sync_presenter();
            ensure_anim_loop();
            let _ = dismiss.try_call(());
        }
        SheetSnapOutcome::Docked => {
            if let Some(dk) = dock {
                dk.set_docked(true);
            }
            sync_presenter();
            ensure_anim_loop();
            let _ = trigger_dock.try_call(());
        }
    });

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

    let is_glass = move || {
        let v = variant_copy.get();
        v == SheetVariant::Glass || (v == SheetVariant::Surface && use_theme().prefers_glass_chrome())
    };
    let resolve_sheet = move || {
        let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
        let props = SheetRecipeProps {
            side,
            dragging: state.with(|s| s.is_dragging()),
            glass: is_glass(),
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
        let dlg_id = dialog_id.clone();
        let b_id = base_id.clone();
        let h_id = handle_id.clone();
        let tid_str = title_id_str.clone();
        let tid_for_aria = title_id_str.clone();
        let sc_id = scroll_id.clone();
        let c_tid = resolved_close_tid.clone();
        let cleanup_key = Rc::clone(&cleanup);
        let children = children.clone();
        let dock_preview = dock_preview.clone();

        let current_morph = move || {
            let theme = use_theme();
            let dir = resolve_layout_dir(dir_copy.get());
            eval_sheet_morph(
                state,
                dock,
                use_native_docked(),
                edge_copy.get(),
                dir,
                theme.radius.lg.max(16.0),
                settled_open_rect.get(),
            )
        };

        let mut root_mods = build_sheet_overlay_mods(
            open_copy,
            dismissible_copy,
            close_bd_copy,
            close_esc_copy,
            edge_copy,
            dir_copy,
            prev_focus_copy,
            presenter_eff_copy,
            presenter,
            state,
            use_native_docked,
            current_morph,
        );

        let handle_opacity = move || {
            current_morph()
                .filter(|m| m.frame.morphing)
                .map(|m| m.frame.content_opacity)
        };
        let (leading_handle, trailing_handle) = build_sheet_handles(
            h_id, edge_copy, dir_copy, show_handle_copy, draggable_copy, state, use_native_docked,
            slot_handle.clone(), slot_handle_bar.clone(), resolve_sheet, sync_presenter,
            apply_outcome, handle_opacity,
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
            resolve_sheet_root_style(
                edge_copy.get(),
                resolve_layout_dir(dir_copy.get()),
                safe_area_copy.get(),
                use_native_docked(),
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
            use_native_docked,
            sync_presenter,
            apply_outcome,
        );

        let sr = slot_root.clone();
        let scontent = slot_content.clone();
        root_mods.push(sheet_destination_mod(dock, edge_copy, mode_copy));
        root_mods.push(body_pan);
        #[cfg(feature = "glass")]
        root_mods.push(nativeview_glass::glass_modifier(move || {
            is_glass().then(|| nativeview_glass::GlassSpec::regular().continuous_corners(true))
        }));

        let content_node = Node::new()
            .test_id(sc_id)
            .data_slot("sheet-content")
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .class(move || resolve_sheet().content.merge(scontent.clone()))
            .on_scroll(move |cx| {
                inner_scroll.set(cx.event().y().max(0.0));
            })
            .child(TraitValueScope::<SafeAreaInsets, _>::new(
                move || {
                    let dir = resolve_layout_dir(dir_copy.get());
                    let active =
                        safe_edges_for_side(safe_area_copy.get(), edge_copy.get().resolve(dir));
                    use_safe_area_insets().consuming(active)
                },
                children.call(),
            ));

        let body_column = Node::new()
            .style(move || {
                let mut s = TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0);
                if let Some(m) = current_morph()
                    && m.frame.morphing
                {
                    s = s.opacity(m.frame.content_opacity);
                }
                s
            })
            .child(header_view)
            .child(content_node);

        let dock_preview_layer = build_dock_preview_layer(dock_preview, move || {
            current_morph()
                .filter(|m| m.frame.morphing)
                .map_or(0.0, |m| m.frame.dock_preview_opacity)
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
                    .modal(true)
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    })))
                    .controls(OptTextProp::Derived(Box::new(move || {
                        trap.with(|t| t.active().map(|s| Cow::Owned(s.to_owned())))
                    }))),
            )
            .with(InteractionProps::new().focusable(true).tab_index(-1i16))
            .class(move || {
                merge_slot_and_class(resolve_sheet().root, sr.clone(), class_copy.get())
            })
            .style(sheet_style)
            .on_press(move |cx| cx.stop_propagation())
            .on_custom("dock", move |_| {
                closed_by_native.set(true);
                let _ = trigger_dock.try_call(());
            })
            .on_custom("close", move |_| {
                if nativeview_timer::now_ms() - last_drag_snap_ms.get() < 140.0 {
                    return;
                }
                if untrack(|| dismissible_copy.get()) {
                    closed_by_native.set(true);
                    let _ = dismiss.try_call(());
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if !latch.is_open() {
                    return;
                }
                let ev = cx.event();
                if ev.key() == "Tab" {
                    let shift = ev.shift();
                    let outcome = trap.with_mut(|t| t.handle_key("Tab", shift));
                    if let FocusTrapAction::FocusChanged(next_id) = outcome {
                        cx.stop_propagation();
                        cleanup_key.borrow_mut().active_focus = Some(next_id.clone());
                        notify_focus_scope(&next_id);
                        if let Some(handler) = on_focus_change {
                            let _ = handler.try_call(Some(next_id));
                        }
                    }
                }
            })
            .child(leading_handle)
            .child(body_column)
            .child(trailing_handle);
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
