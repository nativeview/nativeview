//! Unified edge-anchored [`Sheet`] (`Bottom`, `Top`, `Leading`, `Trailing` with RTL resolution),
//! interactive spring physics, drag-to-dismiss with velocity projection & rubber-banding,
//! inner-scroll handoff, [`SheetPresenter`] scale/corner-rounding/dim/blur scrubbing,
//! `SheetVariant::Glass` (`nv.glass`), `FocusTrap`, single close-request path, and reduced motion.

mod parts;

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_interop::traits::{use_trait, HostToolkit, ReducedMotion};
use nativeview_physics::SpringSpec;
pub use nativeview_primitives::sheet::{
    use_sheet_presenter, DragHandoff, PresenterEffectConfig, PresenterTransform, SheetConfig,
    SheetDetent, SheetEdge, SheetHost, SheetLifecycleState, SheetPresenter, SheetPresenterContext,
    SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken,
};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, Callback, LocalSignal, StoredValue, Task,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, Overlay, ScrollAxes, Transform, Visual};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, table_effect, use_node_rect, use_node_ref, AnyView, AriaProps, ChildrenFn,
    ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Show, TraitValueScope, View,
};

use self::parts::{
    apply_edge_corners, build_body_pan, build_sheet_handle, build_sheet_header,
    live_viewport_extent, resolve_detents, resolve_layout_dir, safe_edges_for_side, scrub_scrim,
    sync_focus_on_open, use_sheet_focus_trap,
};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::focus::{notify_focus_scope, FocusTrapAction};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SheetRecipe, SheetRecipeProps, SheetSlots,
};
use crate::theme::{use_theme, Layer};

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
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SheetSlots {
        root: slot_root,
        handle: slot_handle,
        handle_bar: slot_handle_bar,
        header: slot_header,
        title: slot_title,
        close: slot_close,
        close_label: slot_close_label,
        content: slot_content,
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
    let panel_ref = use_node_ref();
    let panel_rect = use_node_rect(panel_ref);

    let state = LocalSignal::new(untrack(|| {
        let e = edge_copy.get();
        let d = resolve_detents(e, &detents_copy.get(), width_copy.get());
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let mut st = SheetState::new(e, &d, initial_detent_copy.get(), vp)
            .with_dismissible(dismissible_copy.get())
            .with_reduced_motion(use_trait::<ReducedMotion>())
            .with_open_immediate(open_copy.get());
        if let Some(sp) = spring_copy.get() {
            st = st.with_spring(sp);
        }
        st
    }));

    let sync_presenter = move || {
        let Some(p) = presenter else { return };
        let (prog, mounted) = state.with_untracked(|s| (s.progress(), s.is_mounted()));
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let side = untrack(|| edge_copy.get().resolve(dir));
        let eff = untrack(|| presenter_eff_copy.get());
        if mounted {
            if let Some(tok) = presenter_token.get() {
                p.update(tok, side, prog, eff);
            } else {
                let tok = p.register(side, prog, eff);
                presenter_token.set(Some(tok));
            }
        } else if let Some(tok) = presenter_token.get() {
            presenter_token.set(None);
            p.unregister(tok, false);
        }
        if let Some(cb) = on_progress {
            let _ = cb.try_call(prog);
        }
    };

    if untrack(|| open_copy.get()) {
        sync_presenter();
    }

    on_cleanup(move || {
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
        if let Some(p) = presenter
            && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
        {
            p.unregister(tok, true);
        }
    });

    let ensure_anim_loop = move || {
        if untrack(|| use_trait::<HostToolkit>() == HostToolkit::Headless) {
            return;
        }
        if anim_task.try_with(|t| t.is_some()).unwrap_or(false) {
            return;
        }
        let task = nativeview_reactive::spawn(async move {
            let mut last_ms = nativeview_timer::now_ms();
            loop {
                nativeview_timer::sleep_ms(16).await;
                let now = nativeview_timer::now_ms();
                let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                last_ms = now;
                let mut more = false;
                if state.try_write(|s| more = s.step(dt_s)).is_err() {
                    break;
                }
                sync_presenter();
                if !more {
                    break;
                }
            }
            let _ = anim_task.try_write(|slot| slot.take());
        });
        let _ = anim_task.try_write(|slot| *slot = task);
    };

    create_effect(move || {
        let e = edge_copy.get();
        let w = width_copy.get();
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let dis = dismissible_copy.get();
        let sp = spring_copy.get();
        let reduced = use_trait::<ReducedMotion>();
        let measured = panel_rect.get().map(|r| if e.is_vertical() { r.height } else { r.width });
        detents_copy.with(|d| {
            let resolved = resolve_detents(e, d, w);
            state.with_mut(|s| {
                s.set_reduced_motion(reduced);
                s.set_content_extent(measured);
                s.sync_config(e, &resolved, vp, dis, sp);
            });
        });
    });

    let (trap, cleanup) = use_sheet_focus_trap(focusable_copy);

    let cleanup_tr = Rc::clone(&cleanup);
    let latch = use_modal_close_latch_with(open_copy, move |is_open| {
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        sync_focus_on_open(is_open, trap, &cleanup_tr, prev_focus_copy, on_focus_change);
        if is_open {
            closed_by_native.set(false);
            let init_idx = untrack(|| initial_detent_copy.get());
            if !state.with_untracked(|s| s.is_open() && s.progress() >= 0.99) {
                state.with_mut(|s| s.open_at(init_idx, is_live));
                inner_scroll.set(0.0);
                sync_presenter();
                if is_live {
                    ensure_anim_loop();
                }
            }
        } else {
            let is_web = untrack(|| use_trait::<HostToolkit>() == HostToolkit::WebDom);
            let native_closed = closed_by_native.get();
            let animate_close = is_live && !(is_web && native_closed);
            if !animate_close {
                if let Some(p) = presenter
                    && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
                {
                    p.unregister(tok, is_live && native_closed);
                }
                state.with_mut(|s| s.close(false, 0.0));
                if let Some(cb) = on_progress {
                    let _ = cb.try_call(0.0);
                }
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
        if untrack(|| open_copy.get()) {
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            state.with_mut(|s| {
                let idx = s.active_index();
                s.open_at(idx, is_live);
            });
            sync_presenter();
            if is_live {
                ensure_anim_loop();
            }
        }
    };

    let dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    let apply_outcome = Callback::new(move |outcome: SheetSnapOutcome| match outcome {
        SheetSnapOutcome::Snapped { detent, .. } => {
            sync_presenter();
            ensure_anim_loop();
            if let Some(handler) = on_detent_change {
                let _ = handler.try_call(detent);
            }
        }
        SheetSnapOutcome::Dismissed => {
            sync_presenter();
            ensure_anim_loop();
            let _ = dismiss.try_call(());
        }
    });

    let is_glass = move || {
        variant_copy.get() == SheetVariant::Glass
            || (variant_copy.get() == SheetVariant::Surface && use_theme().prefers_glass_chrome())
    };
    let resolve_sheet = move || {
        let dir = resolve_layout_dir(dir_copy.get());
        let side = edge_copy.get().resolve(dir);
        let props = SheetRecipeProps {
            side,
            dragging: state.with(|s| s.is_dragging()),
            glass: is_glass(),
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

        let sheet_mod = crate::components::html_tables::html_dialog_mod(move || {
            let theme = use_theme();
            let is_open = open_copy.get();
            let dis = dismissible_copy.get();
            let dir = resolve_layout_dir(dir_copy.get());
            let edge_val = edge_copy.get();
            let side = edge_val.resolve(dir);
            let frac = state.with(|s| (s.extent_fraction() * 100.0).round() / 100.0);
            let return_focus = prev_focus_copy
                .get()
                .filter(|pf| !pf.is_empty())
                .map(Cow::into_owned);
            let eff_dim = presenter_eff_copy
                .get()
                .or_else(|| presenter.map(|p| p.default_effect()))
                .map(|c| c.dim_alpha);
            let initial_scrim = ColorRgba::from(scrub_scrim(
                theme.scrim,
                state.with_untracked(|s| s.progress()),
                eff_dim,
            ));
            let mounted = is_open || state.with_untracked(|s| s.is_mounted());
            let data = vec![
                ("sheet-edge".to_owned(), edge_val.as_str().to_owned()),
                ("sheet-side".to_owned(), side.as_str().to_owned()),
                ("detent-fraction".to_owned(), format!("{frac:.2}")),
            ];
            (
                mounted,
                OverlaySpec::modal(
                    mounted,
                    dis && close_bd_copy.get(),
                    dis && close_esc_copy.get(),
                    initial_scrim,
                )
                .with_return_focus_id(return_focus),
                data,
            )
        });

        let transform_mod = table_effect(
            Prop::Derived(Box::new(move || {
                let dir = resolve_layout_dir(dir_copy.get());
                state.with(|s| (s.translate_xy(dir), s.opacity()))
            })),
            |tx, node, &((tx_px, ty_px), opacity)| {
                tx.edit::<Transform>(node).translate_x(tx_px).translate_y(ty_px);
                tx.set(node, Visual::OPACITY, opacity);
            },
        );
        let scrim_mod = table_effect(
            Prop::Derived(Box::new(move || {
                let theme = use_theme();
                let p = state.with(|s| s.progress());
                let eff_dim = presenter_eff_copy
                    .get()
                    .or_else(|| presenter.map(|pr| pr.default_effect()))
                    .map(|c| c.dim_alpha);
                scrub_scrim(theme.scrim, p, eff_dim)
            })),
            |tx, node, &scrim_rgba| {
                tx.set(node, Overlay::BACKDROP_COLOR, scrim_rgba);
            },
        );

        let want_handle = move || {
            show_handle_copy
                .get()
                .unwrap_or_else(|| edge_copy.get().is_vertical())
        };
        let handle_after = move || {
            let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
            matches!(side, nativeview_tables::tables::Side::Top | nativeview_tables::tables::Side::Left)
        };
        let leading_handle = Show::new(move || want_handle() && !handle_after(), {
            let h_id = h_id.clone();
            let sh = slot_handle.clone();
            let shb = slot_handle_bar.clone();
            move || {
                build_sheet_handle(
                    h_id.clone(),
                    edge_copy,
                    dir_copy,
                    draggable_copy,
                    state,
                    sh.clone(),
                    shb.clone(),
                    resolve_sheet,
                    sync_presenter,
                    apply_outcome,
                )
            }
        });
        let trailing_handle = Show::new(move || want_handle() && handle_after(), {
            let h_id = h_id.clone();
            let sh = slot_handle.clone();
            let shb = slot_handle_bar.clone();
            move || {
                build_sheet_handle(
                    h_id.clone(),
                    edge_copy,
                    dir_copy,
                    draggable_copy,
                    state,
                    sh.clone(),
                    shb.clone(),
                    resolve_sheet,
                    sync_presenter,
                    apply_outcome,
                )
            }
        });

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
            let theme = use_theme();
            let dir = resolve_layout_dir(dir_copy.get());
            let e = edge_copy.get();
            let side = e.resolve(dir);
            let active_edges = safe_edges_for_side(safe_area_copy.get(), side);
            let safe = use_safe_area_insets().masked(active_edges);
            let (fit_only, ext) = state.with(|s| (s.is_fit_content_only(), s.extent_px()));
            let mut sheet_style = apply_edge_corners(
                TypedStyle::new().z_index(Layer::Modal.z()),
                side,
                theme.radius.lg.max(16.0),
            );
            if !fit_only {
                if e.is_vertical() {
                    let sheet_h = ext;
                    sheet_style = sheet_style.height_px(sheet_h);
                } else {
                    sheet_style = sheet_style.width_px(ext);
                }
            }
            sheet_style = sheet_style
                .merge_opt(nv_style_copy.get().as_ref())
                .add_padding_insets(safe.to_edge_insets());
            sheet_style
        };

        let body_pan = build_body_pan(
            draggable_copy,
            dir_copy,
            inner_scroll,
            state,
            sync_presenter,
            apply_outcome,
        );

        let sr = slot_root.clone();
        let scontent = slot_content.clone();
        let mut root_mods = ModifierList::new();
        root_mods.push(sheet_mod);
        root_mods.push(transform_mod);
        root_mods.push(scrim_mod);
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
            .style(TypedStyle::new().flex_col().flex_grow(1.0).flex_shrink(1.0).min_width_px(0.0).min_height_px(0.0))
            .child(header_view)
            .child(content_node);

        Node::new()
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
            .on_custom("close", move |_| {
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
            .child(trailing_handle)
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
