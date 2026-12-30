//! Visual row drop-zone indicators and 4-edge-clamped floating drag ghost chip.

use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_view::{Node, Show, Text, View};

use super::context_menu::clamp_menu_position;
use super::drag::{RowDragFeedback, monotonic_now_ms};
use super::types::DropValidity;
use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

const GHOST_EST_WIDTH_PX: f32 = 180.0;
const GHOST_EST_HEIGHT_PX: f32 = 28.0;

/// Applies row opacity / outline visual feedback for active tree drags.
pub(crate) fn apply_row_drag_style(
    style: TypedStyle,
    feedback: RowDragFeedback,
    p: DevToolsPalette,
) -> TypedStyle {
    match feedback {
        RowDragFeedback::DraggingSource => style.opacity(0.45),
        RowDragFeedback::DropInsideValid => style.outline(1.5, p.accent),
        RowDragFeedback::DropInvalid => style.outline(1.5, p.error),
        RowDragFeedback::None | RowDragFeedback::DropBefore | RowDragFeedback::DropAfter => style,
    }
}

/// Renders the 2px accent horizontal insertion line + leading dot above (`is_top`) or below a row.
pub(crate) fn drop_line_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    nid: u32,
    is_top: bool,
) -> impl View + use<P> {
    let want = if is_top {
        RowDragFeedback::DropBefore
    } else {
        RowDragFeedback::DropAfter
    };
    Show::new(
        move || state.drag_indicator_for_row(nid) == want,
        move || {
            let tid = if is_top {
                format!("nv-dt-drop-before-{nid}")
            } else {
                format!("nv-dt-drop-after-{nid}")
            };
            Node::new()
                .test_id(tid)
                .style(move || {
                    let base = TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(8.0)
                        .inset_right_px(6.0)
                        .height_px(2.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .bg(pal().accent)
                        .pointer_events_none()
                        .z_index(40);
                    if is_top {
                        base.inset_top_px(0.0)
                    } else {
                        base.inset_bottom_px(0.0)
                    }
                })
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(6.0)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(pal().accent)
                        .pointer_events_none()
                }))
        },
    )
}

/// Renders the floating drag ghost chip mounted on `nv-devtools-root` and clamped on all 4 edges.
pub(crate) fn drag_ghost_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_show = state.clone();
    let s_style = state.clone();
    let s_lbl = state.clone();
    let s_reason = state;
    Show::new(
        move || s_show.active_tree_drag().is_some(),
        move || {
            let st_style = s_style.clone();
            let st_lbl = s_lbl.clone();
            let st_reason = s_reason.clone();
            let st_reason_show = s_reason.clone();
            Node::new()
                .test_id("nv-dt-drag-ghost")
                .style(move || {
                    let p = pal();
                    let (rw, rh) = st_style.source.structure.root_size.get();
                    let drag = st_style.active_tree_drag();
                    let (x, y, invalid) = match drag {
                        Some(d) => {
                            let (cx, cy) = clamp_menu_position(
                                d.pointer_x + 12.0,
                                d.pointer_y + 12.0,
                                rw,
                                rh,
                                GHOST_EST_WIDTH_PX,
                                GHOST_EST_HEIGHT_PX,
                            );
                            (cx, cy, matches!(d.drop, Some(DropValidity::Invalid { .. })))
                        }
                        None => (4.0, 4.0, false),
                    };
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(x)
                        .inset_top_px(y)
                        .max_width_px((rw - 12.0).max(120.0))
                        .z_index(120)
                        .pointer_events_none()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0)
                        .padding_xy(8.0, 4.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(if invalid { p.error } else { p.accent })
                        .bg(if invalid { p.error_bg } else { p.bg_elevated })
                })
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(pal().text)
                        })
                        .child(Text(move || {
                            st_lbl
                                .active_tree_drag()
                                .map(|d| d.source_label)
                                .unwrap_or_default()
                        })),
                )
                .child(Show::new(
                    move || {
                        matches!(
                            st_reason_show.active_tree_drag().and_then(|d| d.drop),
                            Some(DropValidity::Invalid { .. })
                        )
                    },
                    move || {
                        let st_r = st_reason.clone();
                        Node::new()
                            .test_id("nv-dt-drag-invalid-reason")
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(10.0)
                                    .text_color(pal().error)
                                    .bg(ColorRgba::TRANSPARENT)
                            })
                            .child(Text(move || {
                                match st_r.active_tree_drag().and_then(|d| d.drop) {
                                    Some(DropValidity::Invalid { reason, .. }) => reason,
                                    _ => String::new(),
                                }
                            }))
                    },
                ))
        },
    )
}

/// Attaches pointer drag handlers and layout rect tracking to a tree row node.
pub(crate) fn attach_row_drag_handlers(node: Node, state: DevToolsState, nid: u32) -> Node {
    state.track_tree_row(nid);
    let s_layout = state.clone();
    let s_down = state.clone();
    let s_move = state.clone();
    let s_up = state.clone();
    let s_cancel = state.clone();
    let s_ctx = state;
    node.on_layout(move |cx| {
        let ev = cx.event();
        s_layout.record_tree_row_rect(nid, ev.y(), ev.height());
    })
    .on_context_menu(move |cx| {
        cx.prevent_default();
        cx.stop_propagation();
        let ev = cx.event();
        s_ctx.open_tree_context_menu(nid, ev.x(), ev.y());
    })
    .on_pointer(InteractionEvent::PointerDown, move |cx| {
        let ev = cx.event();
        if ev.pointer_button() == 0 {
            s_down.begin_tree_drag_candidate_with_buttons(
                nid,
                ev.x(),
                ev.y(),
                ev.pointer_buttons(),
            );
        }
    })
    .on_pointer(InteractionEvent::PointerMove, move |cx| {
        if untrack(|| s_move.source.structure.drag.with(Option::is_some)) {
            let (x, y, buttons, norm_y, ts_us) = {
                let ev = cx.event();
                (
                    ev.x(),
                    ev.y(),
                    ev.pointer_buttons(),
                    ev.target_norm_y(),
                    ev.timestamp().0,
                )
            };
            cx.stop_propagation();
            s_move.handle_tree_drag_move_event(
                x,
                y,
                buttons,
                Some((nid, norm_y)),
                monotonic_now_ms(Some(ts_us)),
            );
        }
    })
    .on_pointer(InteractionEvent::PointerUp, move |cx| {
        if untrack(|| s_up.source.structure.drag.with(Option::is_some)) {
            cx.stop_propagation();
            s_up.finish_tree_drag();
        }
    })
    .on_pointer(InteractionEvent::PointerCancel, move |cx| {
        if untrack(|| s_cancel.source.structure.drag.with(Option::is_some)) {
            cx.stop_propagation();
            s_cancel.cancel_tree_drag();
        }
    })
}
