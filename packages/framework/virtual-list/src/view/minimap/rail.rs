//! Headless, unstyled, domain-neutral [`ScrollMinimap`] rail primitive mapping a virtualized
//! document, feed, or thread onto a compact vertical or horizontal rail.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, Memo, StoredValue, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    AnyView, FrameLoop, ModifierList, Node, OptProp, OptTextProp, component, table_effect,
    use_node_rect, use_node_ref, use_style_env,
};

use crate::anchor::UserScrollState;
use crate::layout::Axis;
use crate::minimap::{
    MinimapAriaState, MinimapConfig, MinimapMarker, MinimapPreview, MinimapThumbGeometry,
    ResolvedMinimapMarker, ScrubDragState, ScrubStartOutcome, coalesce_markers,
    compute_thumb_geometry, keyboard_step_offset, local_pointer_pos, markers_from_find_matches,
    nearest_marker_at_or_before, sanitize_fraction,
};
use crate::view::controller::VirtualListController;
use crate::view::find::{VirtualFindController, is_ime_key_event};

use super::style::{
    MinimapPreviewCallback, PreviewChannel, SmoothJumpAnim, build_markers_layer,
    build_minimap_aria, build_thumb_view, create_smooth_jump_loop, rail_base_style,
};

/// Headless, domain-neutral scroll minimap rail primitive bound to a [`VirtualListController`].
///
/// Renders a live proportional viewport thumb (clamped to [`MinimapConfig::min_thumb_px`] without
/// ever overflowing rail bounds), optional domain-neutral density/section/landmark markers plus
/// automatic [`VirtualFindController`] match markers, 1:1 pointer-capture drag & click-to-jump
/// with monotonic variable-height `SizeModel` stability, RTL `inline-end` placement, reduced
/// motion support, hover/focus preview callbacks, and full keyboard & WAI-ARIA range semantics.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ScrollMinimap(
    /// Bound [`VirtualListController`] whose scroll offset, viewport, and `SizeModel` drive the rail.
    controller: VirtualListController,
    /// Optional [`VirtualFindController`] whose search hits and active match automatically project
    /// onto the rail.
    #[prop(optional, strip_option)]
    find: Option<VirtualFindController>,
    /// Geometry, placement, keyboard step, and ARIA configuration.
    #[prop(default)]
    config: MinimapConfig,
    /// Optional reactive domain-neutral landmark/section/highlight markers.
    #[prop(default)]
    markers: OptProp<Arc<[MinimapMarker]>>,
    /// Optional explicit main-axis rail length in logical pixels (useful when fixed-size or in
    /// headless tests before layout feedback arrives).
    #[prop(default)]
    rail_length_override: OptProp<f32>,
    /// Optional explicit reduced-motion override (`None` reads `use_style_env().reduced_motion`).
    #[prop(optional, strip_option)]
    reduced_motion_override: Option<bool>,
    /// Optional hover, focus, and scrub preview callback receiving the nearest marker and offset.
    #[prop(optional, strip_option, into)]
    on_preview: Option<MinimapPreviewCallback>,
    /// Optional custom formatter for `aria-valuetext`.
    #[prop(optional, strip_option, into)]
    format_value_text: Option<Callback<MinimapAriaState, String>>,
    /// Optional custom marker renderer overriding the default compact band node.
    #[prop(optional, strip_option, into)]
    render_marker: Option<Callback<ResolvedMinimapMarker, AnyView>>,
    /// Optional custom thumb renderer overriding the default proportional thumb node.
    #[prop(optional, strip_option, into)]
    render_thumb: Option<Callback<MinimapThumbGeometry, AnyView>>,
    /// Optional `test_id` applied to the rail (`{id}`) and thumb (`{id}-thumb`).
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional user [`TypedStyle`] merged onto the rail track node.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional user [`TypedStyle`] merged onto the viewport thumb node.
    #[prop(default)]
    thumb_style: OptProp<TypedStyle>,
    /// Optional extra [`ModifierList`] attached to the rail node.
    #[prop(default)]
    with: ModifierList,
) -> impl nativeview_view::View {
    let axis = config.axis;
    let direction = config.direction;
    let min_thumb_px = config.min_thumb_px;
    let min_marker_px = config.min_marker_px;
    let max_rendered_markers = config.max_rendered_markers;
    let arrow_frac = config.arrow_step_viewport_fraction;
    let page_frac = config.page_step_viewport_fraction;
    let smooth_jump = config.smooth_jump;
    let aria_label = config.aria_label.clone();
    let controls_id = config.controls_id.clone();
    let style_config = config.clone();

    let markers = markers.into_copy();
    let rail_length_override = rail_length_override.into_copy();
    let nv_style = nv_style.into_copy();
    let thumb_style = thumb_style.into_copy();
    let base_id: Option<Arc<str>> = untrack(|| test_id.get().map(|s| Arc::from(s.as_ref())));

    let rail_ref = use_node_ref();
    let rail_rect = use_node_rect(rail_ref);
    let drag_state = Rc::new(RefCell::new(ScrubDragState::default()));
    let preview = PreviewChannel::new(on_preview);
    // Holds `(locked_fraction, locked_thumb_size_px)` while actively dragging so mid-drag
    // variable-height estimate refinements never shrink or jitter the thumb under the pointer.
    let locked_drag: LocalSignal<Option<(f32, f32)>> = LocalSignal::new(None);
    let jump_anim: StoredValue<Option<SmoothJumpAnim>> = StoredValue::new(None);
    let jump_loop_slot: StoredValue<Option<FrameLoop>> = StoredValue::new(None);

    let is_reduced_motion = move || {
        reduced_motion_override.unwrap_or_else(|| untrack(|| use_style_env().reduced_motion))
    };

    let jump_loop = create_smooth_jump_loop(controller, jump_anim, reduced_motion_override);
    let _ = jump_loop_slot.try_write(|s| *s = Some(jump_loop));

    let cancel_smooth_jump = move || {
        let _ = jump_anim.try_write(|a| *a = None);
        let _ = jump_loop_slot.try_with(|s| {
            if let Some(ref lp) = *s {
                lp.stop();
            }
        });
    };

    // Unmounting mid-drag, mid-hover, or mid-smooth-jump must release `UserScrollState::Scrubbing`,
    // cancel any in-flight animation, and clear any active preview reliably.
    {
        let drag_cleanup = Rc::clone(&drag_state);
        let preview_cleanup = preview.clone();
        on_cleanup(move || {
            cancel_smooth_jump();
            let was_dragging = {
                let mut st = drag_cleanup.borrow_mut();
                let active = st.is_active();
                st.cancel();
                active
            };
            if was_dragging {
                let _ = locked_drag.try_set(None);
                controller.set_user_scroll_state(UserScrollState::Idle);
            }
            preview_cleanup.clear();
        });
    }

    let rail_length_sig = Memo::new(move || {
        if let Ok(Some(ov)) = rail_length_override
            .try_with(|opt| crate::view::pos_finite(*opt))
        {
            return ov;
        }
        if let Ok(Some(r)) = rail_rect.try_read() {
            let dim = match axis {
                Axis::Vertical => r.height,
                Axis::Horizontal => r.width,
            };
            if dim.is_finite() && dim > 0.0 {
                return dim;
            }
        }
        let vp = controller.viewport_main().try_read().unwrap_or(0.0);
        if vp.is_finite() && vp > 0.0 { vp } else { 0.0 }
    });

    let thumb_geom = Memo::new(move || {
        let scroll = controller.scroll_offset().try_read().unwrap_or(0.0);
        let total = controller.total_extent().try_read().unwrap_or(0.0);
        let vp = controller.viewport_main().try_read().unwrap_or(0.0);
        let rail_len = rail_length_sig.try_read().unwrap_or(0.0);
        let mut geom = compute_thumb_geometry(scroll, total, vp, rail_len, min_thumb_px);
        if let Ok(Some((f, locked_size))) = locked_drag.try_with(|v| *v)
            && geom.scrollable
            && rail_len > 0.0
        {
            let clamped = sanitize_fraction(f);
            let size = if locked_size.is_finite() && locked_size > 0.0 {
                locked_size.min(rail_len)
            } else {
                geom.size_px
            };
            let travel = (rail_len - size).max(0.0);
            geom.size_px = size;
            geom.travel_px = travel;
            geom.progress = clamped;
            geom.offset_px = (clamped * travel).clamp(0.0, travel);
        }
        geom
    });

    let combined_markers = Memo::new(move || {
        // Subscribe to `total_extent` so variable-height item measurements immediately reposition
        // find-match and item-indexed markers without stale offsets.
        let _ = controller.total_extent().try_read();
        let mut all: Vec<MinimapMarker> = markers
            .try_with(|opt| opt.as_ref().map(|slice| slice.to_vec()).unwrap_or_default())
            .unwrap_or_default();
        if let Some(find_ctrl) = find {
            let item_count = controller.item_count().try_read().unwrap_or(0);
            let active_idx = find_ctrl.active_index().try_read().ok().flatten();
            let find_markers = find_ctrl
                .matches()
                .try_with(|matches| {
                    markers_from_find_matches(matches, active_idx, item_count, |idx| {
                        controller.item_offset_fraction(idx)
                    })
                })
                .unwrap_or_default();
            all.extend(find_markers);
        }
        all
    });

    let resolved_markers = Memo::new(move || {
        let _ = controller.total_extent().try_read();
        let rail_len = rail_length_sig.try_read().unwrap_or(0.0);
        let item_count = controller.item_count().try_read().unwrap_or(0);
        combined_markers
            .try_with(|raw| {
                coalesce_markers(
                    raw,
                    rail_len,
                    min_marker_px,
                    max_rendered_markers,
                    item_count,
                    |idx| controller.item_offset_fraction(idx),
                )
            })
            .unwrap_or_default()
    });

    let emit_preview = {
        let preview = preview.clone();
        move |fraction: f32| {
            if !preview.is_enabled() {
                return;
            }
            let frac = sanitize_fraction(fraction);
            let total = untrack(|| controller.total_extent().try_read()).unwrap_or(0.0);
            let vp = f64::from(untrack(|| controller.viewport_main().try_read()).unwrap_or(0.0));
            let max_s = (total - vp).max(0.0);
            let item_count = untrack(|| controller.item_count().try_read()).unwrap_or(0);
            let marker = untrack(|| {
                combined_markers
                    .try_with(|raw| {
                        nearest_marker_at_or_before(raw, frac, item_count, |idx| {
                            controller.item_offset_fraction(idx)
                        })
                    })
                    .ok()
                    .flatten()
            });
            preview.emit(MinimapPreview {
                fraction: frac,
                offset_px: (f64::from(frac) * max_s).clamp(0.0, max_s),
                marker,
            });
        }
    };

    let markers_layer =
        build_markers_layer(axis, direction, resolved_markers, render_marker, base_id.clone());
    let thumb_view = build_thumb_view(
        axis,
        direction,
        thumb_geom,
        thumb_style,
        render_thumb,
        base_id.as_deref(),
    );
    let aria = build_minimap_aria(
        controller,
        axis,
        aria_label,
        controls_id,
        thumb_geom,
        combined_markers,
        format_value_text,
    );

    let rect_tuple = move || {
        untrack(|| rail_rect.try_read().ok().flatten()).map(|r| (r.x, r.y, r.width, r.height))
    };

    let finish_drag = {
        let drag_state = Rc::clone(&drag_state);
        let preview = preview.clone();
        move |pointer_id: Option<u32>, clear_preview: bool| {
            let was_active = {
                let mut st = drag_state.borrow_mut();
                if !st.is_active() {
                    false
                } else if let Some(pid) = pointer_id
                    && st.pointer_id() != Some(pid)
                {
                    false
                } else {
                    st.cancel();
                    true
                }
            };
            if was_active {
                let _ = locked_drag.try_set(None);
                controller.set_user_scroll_state(UserScrollState::Idle);
                if clear_preview {
                    preview.clear();
                }
            }
        }
    };

    let drag_down = Rc::clone(&drag_state);
    let drag_move = Rc::clone(&drag_state);
    let drag_up = Rc::clone(&drag_state);
    let drag_cancel = Rc::clone(&drag_state);
    let drag_leave = Rc::clone(&drag_state);
    let drag_blur = Rc::clone(&drag_state);
    let emit_down = emit_preview.clone();
    let emit_move = emit_preview.clone();
    let emit_focus = emit_preview.clone();
    let emit_key = emit_preview;
    let finish_up = finish_drag.clone();
    let finish_cancel = finish_drag.clone();
    let finish_lost = finish_drag;
    let preview_move = preview.clone();
    let preview_leave = preview.clone();
    let preview_blur = preview;

    let mut rail_node = Node::new().node_ref(rail_ref);
    if let Some(ref base) = base_id {
        rail_node = rail_node.test_id(base.to_string());
    }

    rail_node
        .aria(aria)
        .with(table_effect(
            || (true, Some(0i16)),
            |tx, node, &(focusable, tab_index)| {
                tx.edit::<Interaction>(node)
                    .focusable(focusable)
                    .tab_index(tab_index);
            },
        ))
        .with(with)
        .style(move || {
            let ov = rail_length_override
                .try_with(|opt| crate::view::pos_finite(*opt))
                .ok()
                .flatten();
            let base = rail_base_style(&style_config, ov);
            nv_style
                .try_with(|extra| base.merge_opt(extra.as_ref()))
                .unwrap_or_else(|_| rail_base_style(&style_config, ov))
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 || !ev.is_primary() || drag_down.borrow().is_active() {
                return;
            }
            cancel_smooth_jump();
            let fallback_len = untrack(|| rail_length_sig.try_read()).unwrap_or(0.0);
            let Some((local_pos, _rail_len)) = local_pointer_pos(
                ev.x(),
                ev.y(),
                ev.target_norm_x(),
                ev.target_norm_y(),
                rect_tuple(),
                axis,
                direction,
                fallback_len,
            ) else {
                return;
            };
            let g = untrack(|| thumb_geom.try_read()).unwrap_or(MinimapThumbGeometry::EMPTY);
            let cur_scroll = untrack(|| controller.scroll_offset().try_read()).unwrap_or(0.0);
            let total = untrack(|| controller.total_extent().try_read()).unwrap_or(0.0);
            let vp = f64::from(untrack(|| controller.viewport_main().try_read()).unwrap_or(0.0));
            let max_scroll = (total - vp).max(0.0);

            let outcome = drag_down
                .borrow_mut()
                .begin(ev.pointer_id(), local_pos, g, cur_scroll, max_scroll);
            match outcome {
                ScrubStartOutcome::Ignored => {}
                ScrubStartOutcome::GrabbedThumb { fraction } => {
                    let _ = cx.set_pointer_capture(cx.current_target());
                    let _ = locked_drag.try_set(Some((fraction, g.size_px)));
                    controller.set_user_scroll_state(UserScrollState::Scrubbing);
                    emit_down(fraction);
                    cx.prevent_default();
                    cx.stop_propagation();
                }
                ScrubStartOutcome::JumpedToTrack {
                    fraction,
                    target_offset,
                } => {
                    let _ = cx.set_pointer_capture(cx.current_target());
                    if smooth_jump
                        && !is_reduced_motion()
                        && (target_offset - cur_scroll).abs() >= 1.0
                    {
                        // Reset any in-flight fling so `jump_loop` does not abort on frame 1, and
                        // keep `locked_drag` unset so the thumb eases with the live scroll offset
                        // until an actual pointer drag begins.
                        if controller.user_scroll_state() != UserScrollState::Idle {
                            controller.set_user_scroll_state(UserScrollState::Idle);
                        }
                        let _ = jump_anim.try_write(|a| {
                            *a = Some(SmoothJumpAnim {
                                start_offset: cur_scroll,
                                target_offset,
                                elapsed_secs: 0.0,
                            });
                        });
                        let started = jump_loop_slot
                            .try_with(|s| s.as_ref().is_some_and(FrameLoop::start))
                            .unwrap_or(false);
                        if !started {
                            let _ = jump_anim.try_write(|a| *a = None);
                            let _ = locked_drag.try_set(Some((fraction, g.size_px)));
                            controller.scrub_to_offset(target_offset);
                        }
                    } else {
                        let _ = locked_drag.try_set(Some((fraction, g.size_px)));
                        controller.scrub_to_offset(target_offset);
                    }
                    emit_down(fraction);
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let ev = cx.event();
            let fallback_len = untrack(|| rail_length_sig.try_read()).unwrap_or(0.0);
            let Some((local_pos, rail_len)) = local_pointer_pos(
                ev.x(),
                ev.y(),
                ev.target_norm_x(),
                ev.target_norm_y(),
                rect_tuple(),
                axis,
                direction,
                fallback_len,
            ) else {
                return;
            };
            let (any_dragging, dragging_this) = {
                let st = drag_move.borrow();
                (st.is_active(), st.pointer_id() == Some(ev.pointer_id()))
            };
            if dragging_this {
                cancel_smooth_jump();
                let total = untrack(|| controller.total_extent().try_read()).unwrap_or(0.0);
                let vp = f64::from(untrack(|| controller.viewport_main().try_read()).unwrap_or(0.0));
                let max_scroll = (total - vp).max(0.0);
                let g = untrack(|| thumb_geom.try_read()).unwrap_or(MinimapThumbGeometry::EMPTY);
                let moved = {
                    let mut st = drag_move.borrow_mut();
                    let locked_sz = st.locked_thumb_size_px().unwrap_or(g.size_px);
                    st.move_to(ev.pointer_id(), local_pos, g.size_px, rail_len, max_scroll)
                        .map(|(f, off)| (f, off, locked_sz))
                };
                if let Some((next_frac, next_offset, locked_sz)) = moved {
                    let _ = locked_drag.try_set(Some((next_frac, locked_sz)));
                    controller.scrub_to_offset(next_offset);
                    emit_move(next_frac);
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            } else if !any_dragging && preview_move.is_enabled() && rail_len > 0.0 {
                let hover_frac = (local_pos / rail_len).clamp(0.0, 1.0);
                emit_move(hover_frac);
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 {
                return;
            }
            let pid = ev.pointer_id();
            let owns_drag = drag_up.borrow().pointer_id() == Some(pid);
            if owns_drag {
                let _ = cx.release_pointer_capture(cx.current_target());
                finish_up(Some(pid), false);
                cx.stop_propagation();
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            let pid = cx.event().pointer_id();
            let owns_drag = drag_cancel.borrow().pointer_id() == Some(pid);
            if owns_drag {
                let _ = cx.release_pointer_capture(cx.current_target());
                cancel_smooth_jump();
                finish_cancel(Some(pid), true);
                cx.stop_propagation();
            }
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
            finish_lost(None, false);
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            if !drag_leave.borrow().is_active() {
                preview_leave.clear();
            }
        })
        .on_focus(move |_| {
            let progress = untrack(|| thumb_geom.try_read()).map_or(0.0, |g| g.progress);
            emit_focus(progress);
        })
        .on_blur(move |_| {
            if !drag_blur.borrow().is_active() {
                preview_blur.clear();
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if is_ime_key_event(ev) || ev.has_primary_modifier() || ev.alt() {
                return;
            }
            let cur = untrack(|| controller.scroll_offset().try_read()).unwrap_or(0.0);
            let total = untrack(|| controller.total_extent().try_read()).unwrap_or(0.0);
            let vp = untrack(|| controller.viewport_main().try_read()).unwrap_or(0.0);
            let max_s = (total - f64::from(vp)).max(0.0);
            let Some(next) = keyboard_step_offset(
                ev.key(),
                cur,
                max_s,
                vp,
                axis,
                direction,
                arrow_frac,
                page_frac,
            ) else {
                return;
            };
            cancel_smooth_jump();
            controller.scroll_to_offset(next);
            let frac = if max_s > 0.0 {
                (next / max_s).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            emit_key(frac);
            cx.prevent_default();
            cx.stop_propagation();
        })
        .child((markers_layer, thumb_view))
}
