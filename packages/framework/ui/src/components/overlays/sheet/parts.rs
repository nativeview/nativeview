//! Sub-parts & geometry helpers for [`super::Sheet`]: safe-area edge masking, viewport extent
//! resolution, per-edge continuous squircle corner radii, scrim alpha scrubbing, and grab handle
//! + header builders.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, EdgeInsets, InteractionEvent};
use nativeview_interop::traits::{use_trait, ContainerSize, HostToolkit};
use nativeview_primitives::sheet::{
    DragHandoff, PresenterEffectConfig, SheetDetent, SheetEdge, SheetLifecycleState,
    SheetPresenterContext, SheetSnapOutcome, SheetState,
};
use nativeview_reactive::{untrack, Callback, CopyProp, LocalSignal, Memo, StoredValue};
use nativeview_store::Rgba;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, Interaction, Overlay, OverlayPresentation, PointerEvents, Side, Transform, Visual,
};
use nativeview_tables::LayoutDirection;
use nativeview_view::{table_effect, AriaProps, ModifierList, Node, OptTextProp, Prop, Show, Text, View};

use crate::components::control_chrome::use_is_rtl;
use crate::components::html_tables::{html_dialog_mod, OverlaySpec};
use crate::components::interactive::{custom_event_f64, InteractionProps};
use crate::components::layout::keyboard::avoiding::{
    effective_bottom_inset, use_keyboard_insets, KeyboardInsets,
};
use crate::components::layout::safe_area::SafeAreaEdges;
use crate::components::layout::Separator;
use crate::components::overlays::sheet::dock::morph::{apply_morph_style, ResolvedSheetMorph};
use crate::components::overlays::TrapCleanupState;
use crate::components::pan::{pan_modifier, PanNodeExt, PanPhase};
use crate::focus::{notify_focus_scope, FocusTrap, FocusTrapAction};
use crate::recipes::SheetSlots;
use crate::theme::{use_theme, Layer};
use nativeview_tables::tables::ScrollAxes;
use nativeview_view::{
    use_safe_area_insets, use_window_safe_area_insets, ChildrenFn, Modifier, ScrollProps,
    TraitValueScope,
};
use std::cell::RefCell;
use std::rc::Rc;

#[inline]
pub(super) fn resolve_layout_dir(override_dir: Option<LayoutDirection>) -> LayoutDirection {
    if use_is_rtl(override_dir) { LayoutDirection::Rtl } else { LayoutDirection::Ltr }
}

#[inline]
pub(super) fn live_viewport_extent(edge: SheetEdge, override_px: Option<f32>) -> f32 {
    if let Some(v) = override_px && v.is_finite() && v > 1.0 {
        return v;
    }
    let cs = use_trait::<ContainerSize>();
    let raw = if edge.is_vertical() { cs.height } else { cs.width };
    if raw.is_finite() && raw > 100.0 { raw } else if edge.is_vertical() { 800.0 } else { 1200.0 }
}

#[inline]
pub(super) fn safe_edges_for_side(mask: SafeAreaEdges, side: Side) -> SafeAreaEdges {
    match side {
        Side::Left => mask.without(SafeAreaEdges::RIGHT),
        Side::Right => mask.without(SafeAreaEdges::LEFT),
        Side::Bottom => mask.without(SafeAreaEdges::TOP),
        Side::Top => mask.without(SafeAreaEdges::BOTTOM),
    }
}

#[inline]
pub(super) fn resolve_detents(edge: SheetEdge, detents: &[SheetDetent], width_px: f32) -> Vec<SheetDetent> {
    if !detents.is_empty() {
        return detents.to_vec();
    }
    if edge.is_horizontal() {
        vec![SheetDetent::Px(if width_px.is_finite() && width_px > 0.0 { width_px } else { 320.0 })]
    } else {
        vec![SheetDetent::Half]
    }
}

#[inline]
pub(super) fn scrub_scrim(base: ColorRgba, progress: f32, presenter_dim: Option<f32>) -> Rgba {
    let p = progress.clamp(0.0, 1.0);
    let max_a = match presenter_dim {
        Some(a) if a.is_finite() => (a.clamp(0.0, 1.0) * 255.0).round() as u8,
        _ => base.a,
    };
    let scaled_a = (f32::from(max_a) * p).round().clamp(0.0, 255.0) as u8;
    Rgba::new(base.r, base.g, base.b, scaled_a)
}

/// Applies continuous squircle rounding only to the two inner corners facing the viewport.
#[inline]
pub(super) fn apply_edge_corners(style: TypedStyle, side: Side, radius: f32) -> TypedStyle {
    let r = CornerSpec::new(radius, CornerKind::Squircle);
    let sq = CornerSpec::new(0.0, CornerKind::Round);
    match side {
        Side::Bottom => style.corners(r, r, sq, sq),
        Side::Top => style.corners(sq, sq, r, r),
        Side::Left => style.corners(sq, r, r, sq),
        Side::Right => style.corners(r, sq, sq, r),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_handle(
    handle_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    draggable_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    slot_handle: StyleSpec,
    slot_handle_bar: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
    handle_opacity: impl Fn() -> Option<f32> + Copy + 'static,
) -> Node {
    let val_now = Memo::new(move || (state.with(|s| s.extent_fraction()) * 100.0).round() as i32);
    let val_min = Memo::new(move || (state.with(|s| s.min_fraction()) * 100.0).round() as i32);
    let val_max = Memo::new(move || (state.with(|s| s.max_fraction()) * 100.0).round() as i32);
    Node::new()
        .test_id(handle_id)
        .data_slot("sheet-handle")
        .aria(
            AriaProps::new()
                .role(AriaRole::Slider)
                .label("Sheet size")
                .orientation(move || {
                    if edge_copy.get().is_vertical() {
                        AriaOrientation::Vertical
                    } else {
                        AriaOrientation::Horizontal
                    }
                })
                .value_now(move || Some(val_now.get() as f32))
                .value_min(move || Some(val_min.get() as f32))
                .value_max(move || Some(val_max.get() as f32)),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .class(move || resolve_sheet().handle.merge(slot_handle.clone()))
        .style(move || {
            let s = TypedStyle::new().capture_on_primary_down();
            if let Some(op) = handle_opacity() { s.opacity(op) } else { s }
        })
        // The handle owns its touches: the panel's body pan must neither start on them nor, with a
        // finger already resting on the body, keep driving the sheet.
        .on_event::<Interaction>(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_pan(move |pan| {
            if !untrack(|| draggable_copy.get()) {
                return;
            }
            let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            match pan.phase {
                PanPhase::Start => {
                    body_owned.set(false);
                    state.with_mut(|s| s.begin_drag(true));
                }
                PanPhase::Move => {
                    if pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3 {
                        state.with_mut(|s| {
                            let _ = s.update_drag_2d(dir, pan.total_dx, pan.total_dy, 0.0);
                        });
                        sync_presenter();
                    }
                }
                PanPhase::End if state.with_untracked(|s| s.is_dragging()) => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, pan.vx, pan.vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
                PanPhase::Cancel if state.with_untracked(|s| s.is_dragging()) => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, 0.0, 0.0, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
                _ => {}
            }
        })
        .on_custom("setnumericvalue", move |cx| {
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            if let Some(pct) = custom_event_f64(cx.event())
                && let Some(outcome) = state.with_mut(|s| s.set_value_percent(pct, is_live))
            {
                let _ = apply_outcome.try_call(outcome);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key().to_owned();
            let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            if let Some(outcome) = state.with_mut(|s| s.handle_key(&key, dir, is_live)) {
                cx.stop_propagation();
                let _ = apply_outcome.try_call(outcome);
            }
        })
        .child(
            Node::new()
                .data_slot("sheet-handle-bar")
                .class(move || resolve_sheet().handle_bar.merge(slot_handle_bar.clone())),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_header(
    title_id_str: String,
    close_tid: String,
    title_copy: CopyProp<Option<Cow<'static, str>>>,
    close_copy: CopyProp<Option<Cow<'static, str>>>,
    close_a11y_copy: CopyProp<Option<Cow<'static, str>>>,
    slot_header: StyleSpec,
    slot_title: StyleSpec,
    slot_close: StyleSpec,
    slot_close_label: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    dismiss: Callback<()>,
) -> impl View {
    Show::new(
        move || title_copy.get().is_some() || close_copy.get().is_some(),
        move || {
            let tid = title_id_str.clone();
            let c_tid = close_tid.clone();
            let sh_inner = slot_header.clone();
            let st_inner = slot_title.clone();
            let sc_inner = slot_close.clone();
            let scl_inner = slot_close_label.clone();
            let title_slot = Show::new(
                move || title_copy.get().is_some(),
                move || {
                    let tid = tid.clone();
                    let st = st_inner.clone();
                    Text(move || title_copy.get().unwrap_or(Cow::Borrowed("")))
                        .debug_id(tid.clone())
                        .test_id(tid)
                        .data_slot("sheet-title")
                        .class(move || resolve_sheet().title.merge(st.clone()))
                },
            )
            .fallback(Node::new);

            let close_slot = Show::new(
                move || close_copy.get().is_some(),
                move || {
                    let c_tid = c_tid.clone();
                    let sc = sc_inner.clone();
                    let scl = scl_inner.clone();
                    crate::components::actions::Pressable::builder()
                        .test_id(c_tid)
                        .data_slot("sheet-close")
                        .accessibility_label(OptTextProp::Derived(Box::new(move || {
                            close_a11y_copy.get().or_else(|| close_copy.get())
                        })))
                        .class(Prop::Derived(Box::new(move || {
                            resolve_sheet().close.merge(sc.clone())
                        })))
                        .on_press(dismiss)
                        .children(
                            Text(move || close_copy.get().unwrap_or(Cow::Borrowed("")))
                                .data_slot("sheet-close-label")
                                .class(move || {
                                    resolve_sheet().close_label.merge(scl.clone())
                                }),
                        )
                        .build()
                },
            );

            (
                Node::new()
                    .data_slot("sheet-header")
                    .class(move || resolve_sheet().header.merge(sh_inner.clone()))
                    .child(title_slot)
                    .child(close_slot),
                Separator::builder().build(),
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_body_pan(
    draggable_copy: CopyProp<bool>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    inner_scroll: StoredValue<f32>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
) -> impl Modifier {
    pan_modifier(move |pan| {
        if !untrack(|| draggable_copy.get()) || untrack(use_native_docked) {
            body_owned.set(false);
            return;
        }
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        match pan.phase {
            PanPhase::Start => {
                if state.with_untracked(|s| s.is_dragging()) {
                    body_owned.set(false);
                } else {
                    body_owned.set(true);
                    state.with_mut(|s| s.begin_drag(false));
                }
            }
            PanPhase::Move if body_owned.get() && (pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3) => {
                let scroll_off = inner_scroll.get();
                let moved = state.with_mut(|s| {
                    matches!(
                        s.update_drag_2d(dir, pan.total_dx, pan.total_dy, scroll_off),
                        DragHandoff::SheetMoved { .. }
                    )
                });
                if moved {
                    sync_presenter();
                }
            }
            PanPhase::End | PanPhase::Cancel => {
                if !body_owned.get() {
                    return;
                }
                body_owned.set(false);
                if state.with_untracked(|s| s.is_dragging()) {
                    let (vx, vy) = if pan.phase == PanPhase::End { (pan.vx, pan.vy) } else { (0.0, 0.0) };
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, vx, vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                } else if state.with_mut(|s| s.cancel_pending_drag()) {
                    sync_presenter();
                    ensure_anim_loop();
                }
            }
            _ => {}
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_overlay_mods(
    open_copy: CopyProp<bool>,
    dismissible_copy: CopyProp<bool>,
    close_bd_copy: CopyProp<bool>,
    close_esc_copy: CopyProp<bool>,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    presenter_eff_copy: CopyProp<Option<PresenterEffectConfig>>,
    presenter: Option<SheetPresenterContext>,
    state: LocalSignal<SheetState>,
    dialog_resync_nonce: LocalSignal<u32>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    current_morph: impl Fn() -> Option<ResolvedSheetMorph> + Copy + 'static,
) -> ModifierList {
    let mut mods = ModifierList::new();
    let detent_pct = Memo::new(move || (state.with(|s| s.extent_fraction()) * 100.0).round() as u32);
    let dragging = Memo::new(move || state.with(|s| s.is_dragging()));
    let opening = Memo::new(move || state.with(|s| s.lifecycle() == SheetLifecycleState::Opening));
    mods.push(html_dialog_mod(move || {
        let _resync = dialog_resync_nonce.get();
        let theme = use_theme();
        let is_open = open_copy.get();
        let dis = dismissible_copy.get();
        let native_dk = use_native_docked();
        let dir = resolve_layout_dir(dir_copy.get());
        let edge_val = edge_copy.get();
        let side = edge_val.resolve(dir);
        let frac = detent_pct.get() as f32 / 100.0;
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
        let allow_close = is_open && dis && !dragging.get();
        // The release that ends an opening drag also clicks the backdrop, so a press there does not
        // count until the sheet has opened. A key press is always meant: `Escape` interrupts.
        let allow_backdrop = allow_close && !opening.get();
        let data = vec![
            ("sheet-edge".to_owned(), edge_val.as_str().to_owned()),
            ("sheet-side".to_owned(), side.as_str().to_owned()),
            ("detent-fraction".to_owned(), format!("{frac:.2}")),
        ];
        let mut spec = OverlaySpec::modal(
            mounted,
            allow_backdrop && close_bd_copy.get(),
            allow_close && close_esc_copy.get(),
            initial_scrim,
        )
        .with_return_focus_id(return_focus);
        if native_dk {
            spec = spec.with_presentation(OverlayPresentation::Native);
        }
        (mounted, spec, data)
    }));
    mods.push(table_effect(
        Prop::Derived(Box::new(move || {
            if use_native_docked() {
                return ((0.0f32, 0.0f32), 1.0f32);
            }
            if let Some(m) = current_morph() {
                if m.frame.morphing || state.with(|s| s.is_reduced_motion()) {
                    return ((0.0, 0.0), m.frame.panel_opacity);
                }
                let dir = resolve_layout_dir(dir_copy.get());
                return (state.with(|s| s.translate_xy(dir)), m.frame.panel_opacity);
            }
            let dir = resolve_layout_dir(dir_copy.get());
            state.with(|s| (s.translate_xy(dir), s.opacity()))
        })),
        |tx, node, &((tx_px, ty_px), opacity)| {
            tx.edit::<Transform>(node).translate_x(tx_px).translate_y(ty_px);
            tx.set(node, Visual::OPACITY, opacity);
        },
    ));
    mods.push(table_effect(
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
    ));
    mods
}

/// Resolves the sheet container's dynamic [`TypedStyle`]: native Layer 2 fills the OS sheet VC
/// cleanly without duplicate corners/height; Layer 1 applies edge squircles, extent, and morph.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_sheet_root_style(
    edge: SheetEdge,
    dir: LayoutDirection,
    safe_mask: SafeAreaEdges,
    native_docked: bool,
    has_handle: bool,
    state: LocalSignal<SheetState>,
    nv_style: Option<&TypedStyle>,
    morph: Option<ResolvedSheetMorph>,
) -> TypedStyle {
    let theme = use_theme();
    let side = edge.resolve(dir);
    let safe = use_safe_area_insets().masked(safe_edges_for_side(safe_mask, side));
    let kb = use_keyboard_insets();
    let eff_bottom = if side == Side::Bottom {
        effective_bottom_inset(safe.bottom, kb)
    } else {
        safe.bottom
    };
    if native_docked {
        // Match UIKit `UIModalPresentationPageSheet` (`largeDetent`) content height so bottom
        // actions and `sheet-content` scrolling never clip past the presented sheet's bottom edge,
        // while keeping clean top clearance and avoiding the soft keyboard.
        let cs = use_trait::<ContainerSize>();
        let win_safe = use_window_safe_area_insets();
        let mut s = TypedStyle::new().width_pct(100.0).max_height_pct(100.0);
        if cs.height.is_finite() && cs.height > 200.0 {
            let compact = !cs.width.is_finite()
                || cs.width <= 100.0
                || crate::theme::Breakpoint::from_width(cs.width) == crate::theme::Breakpoint::Compact;
            let sheet_h = if compact {
                (cs.height - win_safe.top - 12.0).max(240.0)
            } else {
                (cs.height - win_safe.top - 48.0).min(720.0).max(320.0)
            };
            s = s.height_px(sheet_h);
        } else {
            s = s.height_pct(100.0);
        }
        return s.merge_opt(nv_style).add_padding_insets(EdgeInsets {
            top: if has_handle { safe.top } else { safe.top.max(theme.spacing.md) },
            right: safe.right,
            bottom: eff_bottom,
            left: safe.left,
        });
    }
    let (fit_only, ext) = state.with(|s| (s.is_fit_content_only(), s.extent_px()));
    let mut s = apply_edge_corners(
        TypedStyle::new().z_index(Layer::Modal.z()),
        side,
        theme.radius.lg.max(16.0),
    );
    if !fit_only {
        s = if edge.is_vertical() {
            s.height_px(ext)
        } else {
            s.width_px(ext)
        };
    }
    let mut insets = safe.to_edge_insets();
    if side == Side::Bottom && morph.is_none_or(|m| !m.frame.morphing) {
        insets.bottom = eff_bottom;
    }
    s = s.merge_opt(nv_style).add_padding_insets(insets);
    if let Some(m) = morph
        && m.frame.morphing
    {
        s = apply_morph_style(s, side, m);
    }
    s
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_handles(
    h_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    show_handle_copy: CopyProp<Option<bool>>,
    draggable_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    slot_handle: StyleSpec,
    slot_handle_bar: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
    handle_opacity: impl Fn() -> Option<f32> + Copy + 'static,
) -> (impl View, impl View) {
    let want_handle = move || {
        show_handle_copy
            .get()
            .unwrap_or_else(|| edge_copy.get().is_vertical())
    };
    let handle_after = move || {
        let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
        matches!(side, Side::Top | Side::Left)
    };
    // Native sheet: UIKit owns the drag and its accessibility, so the pill (which must match the
    // docked bar's across the transition) is decorative.
    let (native_id, native_handle, native_bar) = (h_id.clone(), slot_handle.clone(), slot_handle_bar.clone());
    let native_pill = Show::new(
        move || want_handle() && !handle_after() && use_native_docked(),
        move || {
            let (handle, bar) = (native_handle.clone(), native_bar.clone());
            Node::new()
                .test_id(native_id.clone())
                .data_slot("sheet-handle")
                .aria(AriaProps::new().hidden(true))
                .class(move || resolve_sheet().handle.merge(handle.clone()))
                .style(TypedStyle::new().pointer_events(PointerEvents::None))
                .child(
                    Node::new()
                        .data_slot("sheet-handle-bar")
                        .class(move || resolve_sheet().handle_bar.merge(bar.clone())),
                )
        },
    );
    let handle = Rc::new(move || {
        build_sheet_handle(
            h_id.clone(),
            edge_copy,
            dir_copy,
            draggable_copy,
            state,
            body_owned,
            slot_handle.clone(),
            slot_handle_bar.clone(),
            resolve_sheet,
            sync_presenter,
            apply_outcome,
            handle_opacity,
        )
    });
    let leading_build = Rc::clone(&handle);
    let leading = Show::new(move || want_handle() && !handle_after() && !use_native_docked(), move || leading_build());
    let trailing = Show::new(move || want_handle() && handle_after() && !use_native_docked(), move || handle());
    ((leading, native_pill), trailing)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_content_node(
    sc_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    inner_scroll: StoredValue<f32>,
    scontent: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    children: ChildrenFn,
) -> Node {
    Node::new()
        .test_id(sc_id)
        .data_slot("sheet-content")
        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
        .class(move || resolve_sheet().content.merge(scontent.clone()))
        .on_scroll(move |cx| inner_scroll.set(cx.event().y().max(0.0)))
        .child(TraitValueScope::<nativeview_interop::traits::SafeAreaInsets, _>::new(
            move || {
                let dir = resolve_layout_dir(dir_copy.get());
                let active = safe_edges_for_side(safe_area_copy.get(), edge_copy.get().resolve(dir));
                use_safe_area_insets().consuming(active)
            },
            TraitValueScope::<KeyboardInsets, _>::new(
                move || {
                    let dir = resolve_layout_dir(dir_copy.get());
                    if edge_copy.get().resolve(dir) == Side::Bottom {
                        KeyboardInsets::default()
                    } else {
                        use_keyboard_insets()
                    }
                },
                children.call(),
            ),
        ))
}

pub(super) fn handle_sheet_tab_key(
    shift: bool,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    on_focus_change: Option<Callback<Option<String>>>,
) -> bool {
    if let FocusTrapAction::FocusChanged(next_id) = trap.with_mut(|t| t.handle_key("Tab", shift)) {
        cleanup.borrow_mut().active_focus = Some(next_id.clone());
        notify_focus_scope(&next_id);
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(Some(next_id));
        }
        return true;
    }
    false
}
