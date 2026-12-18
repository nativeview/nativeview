//! Sub-parts & geometry helpers for [`super::Sheet`]: safe-area edge masking, viewport extent
//! resolution, per-edge continuous squircle corner radii, scrim alpha scrubbing, and grab handle
//! + header builders.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_interop::traits::{use_trait, ContainerSize, HostToolkit};
use nativeview_primitives::sheet::{DragHandoff, SheetDetent, SheetEdge, SheetSnapOutcome, SheetState};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, LocalSignal, StoredValue};
use nativeview_store::Rgba;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{AriaOrientation, AriaRole, Side};
use nativeview_tables::LayoutDirection;
use nativeview_view::{AriaProps, Node, OptTextProp, Prop, Show, Text, View};

use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::{custom_event_f64, InteractionProps};
use crate::components::layout::safe_area::SafeAreaEdges;
use crate::components::layout::Separator;
use crate::components::overlays::{register_trap_cleanup, TrapCleanupState};
use crate::components::pan::{pan_modifier, PanNodeExt, PanPhase};
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusTrap, FocusableEntry,
};
use crate::recipes::SheetSlots;
use nativeview_view::Modifier;

#[inline]
pub(super) fn resolve_layout_dir(override_dir: Option<LayoutDirection>) -> LayoutDirection {
    if use_is_rtl(override_dir) {
        LayoutDirection::Rtl
    } else {
        LayoutDirection::Ltr
    }
}

#[inline]
pub(super) fn live_viewport_extent(edge: SheetEdge, override_px: Option<f32>) -> f32 {
    if let Some(v) = override_px
        && v.is_finite()
        && v > 1.0
    {
        return v;
    }
    let cs = use_trait::<ContainerSize>();
    let raw = if edge.is_vertical() { cs.height } else { cs.width };
    if raw.is_finite() && raw > 100.0 {
        raw
    } else if edge.is_vertical() {
        800.0
    } else {
        1200.0
    }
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
        let w = if width_px.is_finite() && width_px > 0.0 {
            width_px
        } else {
            320.0
        };
        vec![SheetDetent::Px(w)]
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
    slot_handle: StyleSpec,
    slot_handle_bar: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
) -> Node {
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
                .value_now(move || Some((state.with(|s| s.extent_fraction()) * 100.0).round()))
                .value_min(move || Some((state.with(|s| s.min_fraction()) * 100.0).round()))
                .value_max(move || Some((state.with(|s| s.max_fraction()) * 100.0).round())),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .class(move || resolve_sheet().handle.merge(slot_handle.clone()))
        .style(TypedStyle::new().capture_on_primary_down())
        .on_pan(move |pan| {
            if !untrack(|| draggable_copy.get()) {
                return;
            }
            let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            match pan.phase {
                PanPhase::Start => {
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
                PanPhase::End => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, pan.vx, pan.vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
                PanPhase::Cancel => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, 0.0, 0.0, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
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

pub(super) fn build_body_pan(
    draggable_copy: CopyProp<bool>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    inner_scroll: StoredValue<f32>,
    state: LocalSignal<SheetState>,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
) -> impl Modifier {
    pan_modifier(move |pan| {
        if !untrack(|| draggable_copy.get()) {
            return;
        }
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        match pan.phase {
            PanPhase::Start => state.with_mut(|s| s.begin_drag(false)),
            PanPhase::Move if pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3 => {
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
}

pub(super) fn use_sheet_focus_trap(
    focusable_copy: CopyProp<Vec<String>>,
) -> (LocalSignal<FocusTrap>, Rc<RefCell<TrapCleanupState>>) {
    let focus_scope = use_focus_scope();
    let cleanup = Rc::new(RefCell::new(TrapCleanupState::default()));
    register_trap_cleanup(Rc::clone(&cleanup), focus_scope);
    let trap = LocalSignal::new(untrack(|| {
        focusable_copy.with(|ids| FocusTrap::from_ids(ids.iter().cloned()))
    }));
    create_effect(move || {
        focusable_copy.with(|ids| {
            let needs_sync = trap.with_untracked(|t| {
                let existing = t.scope().items();
                existing.len() != ids.len()
                    || existing
                        .iter()
                        .zip(ids.iter())
                        .any(|(entry, fid)| entry.disabled || entry.id != *fid)
            });
            if needs_sync {
                trap.with_mut(|t| {
                    t.scope_mut()
                        .set_items(ids.iter().cloned().map(FocusableEntry::new).collect());
                });
            }
        });
    });
    (trap, cleanup)
}

pub(super) fn sync_focus_on_open(
    is_open: bool,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    on_focus_change: Option<Callback<Option<String>>>,
) {
    if is_open {
        let prev = untrack(|| prev_focus_copy.get())
            .filter(|pf| !pf.is_empty())
            .map(Cow::into_owned)
            .or_else(current_focused_id);
        let initial_focus = trap.with_mut(|t| t.activate(prev.clone()).map(str::to_owned));
        {
            let mut c = cleanup.borrow_mut();
            c.active = true;
            c.previous_focus = prev;
            c.active_focus = initial_focus.clone();
        }
        if let Some(ref fid) = initial_focus {
            notify_focus_scope(fid);
        }
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(initial_focus);
        }
    } else {
        let restored = if trap.with_untracked(|t| t.is_open()) {
            trap.with_mut(|t| t.deactivate())
        } else {
            cleanup.borrow_mut().previous_focus.take()
        };
        {
            let mut c = cleanup.borrow_mut();
            c.active = false;
            c.previous_focus = None;
            c.active_focus = None;
        }
        if let Some(ref fid) = restored {
            notify_focus_scope(fid);
        }
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(restored);
        }
    }
}
