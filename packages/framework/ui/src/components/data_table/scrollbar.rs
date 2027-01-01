//! Top horizontal scrollbar thumb ([`DataTableTopScrollbar`]) synchronized 1:1 with
//! [`DataTableHandle`]'s body horizontal scroll offset (pointer drag, track-local click jump,
//! keyboard arrows, and RTL mirroring).

use nativeview_abi::InteractionEvent;
use nativeview_primitives::data_table::{
    DEFAULT_MIN_SCROLL_THUMB_PX, TableLayoutMode, TopScrollbarMetrics,
};
use nativeview_reactive::{LocalSignal, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind};
use nativeview_tables::{LayoutDirection, StylePatchExt};
use nativeview_view::{
    AriaProps, Node, OptProp, OptTextProp, Show, View, component, use_node_rect, use_node_ref,
};

use crate::components::data_table::handle::DataTableHandle;
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::parts::use_is_rtl;
use crate::theme::use_theme;

const KEYBOARD_SCROLL_STEP_PX: f64 = 64.0;

/// Top horizontal scrollbar thumb synchronized 1:1 with [`DataTableHandle`]'s horizontal body
/// scroll offset.
#[component]
pub fn DataTableTopScrollbar(
    /// Bound table controller.
    table: DataTableHandle,
    /// Optional explicit text/layout direction (inherits ambient locale when omitted).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Optional `test_id`.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    let direction = direction.into_copy();
    let tid_opt = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let track_width = LocalSignal::new(0.0f32);
    let track_ref = use_node_ref();
    let track_rect = use_node_rect(track_ref);
    let drag_start_scroll = StoredValue::new(0.0f64);

    let effective_track_w = move || {
        let measured = track_width.get();
        if measured > 0.0 {
            measured
        } else {
            table.viewport_width().max(1.0) as f32
        }
    };

    Show::new(
        move || {
            let _ = table.scroll_rev_signal().get();
            let _ = table.columns_rev_signal().get();
            let _ = table.layout_mode_rev_signal().get();
            let _ = table.rows_rev_signal().get();
            if table.layout_mode() != TableLayoutMode::Table || table.displayed_len() == 0 {
                return false;
            }
            let rtl = use_is_rtl(direction.get());
            table
                .top_scrollbar_metrics(effective_track_w(), rtl)
                .visible
        },
        move || {
            let mut track = Node::new()
                .node_ref(track_ref)
                .data_slot("data-table-top-scrollbar")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Slider)
                        .label("Horizontal table scroll")
                        .orientation(AriaOrientation::Horizontal)
                        .value_min(Some(0.0))
                        .value_max(Some(100.0))
                        .value_now(move || {
                            let _ = table.scroll_rev_signal().get();
                            let rtl = use_is_rtl(direction.get());
                            let m = table.top_scrollbar_metrics(effective_track_w(), rtl);
                            Some((m.progress * 100.0).round())
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_resize(move |cx| {
                    let w = cx.event().width();
                    if w.is_finite() && w > 0.0 {
                        track_width.set(w);
                    }
                })
                .on_press(move |cx| {
                    let ev = cx.event();
                    let tw = effective_track_w();
                    let local_x = ev.target_norm_x().map_or_else(
                        || {
                            let origin_x = track_rect.get().map_or(0.0, |r| r.x);
                            (ev.x() - origin_x).clamp(0.0, tw)
                        },
                        |nx| (nx * tw).clamp(0.0, tw),
                    );
                    let rtl = use_is_rtl(direction.get());
                    let cw = table.horizontal_content_width_px() as f64;
                    let vw = table.viewport_width();
                    let next = TopScrollbarMetrics::scroll_x_for_track_click(
                        local_x,
                        cw,
                        vw,
                        tw,
                        DEFAULT_MIN_SCROLL_THUMB_PX,
                        rtl,
                    );
                    table.set_scroll_x_from_chrome(next);
                })
                .on_custom("setnumericvalue", move |cx| {
                    if let Some(v) = crate::parts::custom_event_f64(cx.event()) {
                        let frac = (v / 100.0).clamp(0.0, 1.0);
                        let max_x = (table.horizontal_content_width_px() as f64
                            - table.viewport_width())
                        .max(0.0);
                        table.set_scroll_x_from_chrome(frac * max_x);
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    let rtl = use_is_rtl(direction.get());
                    let cur = table.scroll_x();
                    let max_x = (table.horizontal_content_width_px() as f64
                        - table.viewport_width())
                    .max(0.0);
                    let next = match ev.key() {
                        "ArrowLeft" => Some(if rtl {
                            (cur + KEYBOARD_SCROLL_STEP_PX).min(max_x)
                        } else {
                            (cur - KEYBOARD_SCROLL_STEP_PX).max(0.0)
                        }),
                        "ArrowRight" => Some(if rtl {
                            (cur - KEYBOARD_SCROLL_STEP_PX).max(0.0)
                        } else {
                            (cur + KEYBOARD_SCROLL_STEP_PX).min(max_x)
                        }),
                        "Home" => Some(0.0),
                        "End" => Some(max_x),
                        _ => None,
                    };
                    if let Some(sx) = next {
                        cx.prevent_default();
                        cx.stop_propagation();
                        table.set_scroll_x_from_chrome(sx);
                    }
                })
                .style(move || {
                    let theme = use_theme();
                    let focus = theme.border.focus;
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .min_height_px(12.0)
                        .padding_xy(0.0, 2.0)
                        .background(theme.surface.subtle)
                        .border_bottom_width(1.0)
                        .border_bottom_color(theme.border.subtle)
                        .cursor(CursorKind::Pointer)
                        .overflow_clip()
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
                })
                .child(
                    Node::new()
                        .data_slot("data-table-top-scrollbar-thumb")
                        .on_press(|cx| cx.stop_propagation())
                        .on_pan(move |ev| match ev.phase {
                            PanPhase::Start => drag_start_scroll.set(table.scroll_x()),
                            PanPhase::Move => {
                                let tw = effective_track_w();
                                let rtl = use_is_rtl(direction.get());
                                let cw = table.horizontal_content_width_px() as f64;
                                let vw = table.viewport_width();
                                let next = TopScrollbarMetrics::scroll_x_for_drag_delta(
                                    drag_start_scroll.get(),
                                    ev.total_dx,
                                    cw,
                                    vw,
                                    tw,
                                    DEFAULT_MIN_SCROLL_THUMB_PX,
                                    rtl,
                                );
                                table.set_scroll_x_from_chrome(next);
                            }
                            PanPhase::Cancel => {
                                table.set_scroll_x_from_chrome(drag_start_scroll.get());
                            }
                            PanPhase::End => {}
                        })
                        .style(move || {
                            let _ = table.scroll_rev_signal().get();
                            let _ = table.columns_rev_signal().get();
                            let theme = use_theme();
                            let rtl = use_is_rtl(direction.get());
                            let m = table.top_scrollbar_metrics(effective_track_w(), rtl);
                            TypedStyle::new()
                                .position_absolute()
                                .inset_top_px(2.0)
                                .inset_left_px(m.thumb_offset_px)
                                .width_px(m.thumb_width_px)
                                .min_height_px(8.0)
                                .radius(theme.radius.full)
                                .background(theme.border.strong)
                                .capture_on_primary_down()
                                .cursor(CursorKind::Grab)
                        }),
                );
            if let Some(ref tid) = tid_opt {
                track = track.test_id(tid.clone());
            }
            track
        },
    )
}
