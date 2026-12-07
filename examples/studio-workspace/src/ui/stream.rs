//! Virtualized 100,000-row Stream view (`ActiveView::Stream100k`) rendered in O(viewport).
//!
//! `Stream100kPanel` subscribes to the `stream` domain only and is backed by a cached
//! Fenwick-tree [`StreamVirtualEngine`] with recycled viewport slots (`slot_idx`), so
//! 100,000-row jumps and scroll events update ONLY the `~13` visible rows without touching
//! the sidebar or Studio panel.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Scroll;
use nativeview_view::{For, Prop, Show, View, component, table_effect, view};

use crate::ui::store::use_studio;
use crate::ui::style::{
    StudioStyleExt, data_attrs_effect, pressable_mod, row_between, text_style, use_studio_style,
};
use crate::virtual_list::{
    DEFAULT_STREAM_ROW_COUNT, StreamVirtualEngine, VirtualRowMeta, VirtualSlice,
};

#[derive(Debug, Clone, PartialEq)]
struct StreamSnapshot {
    window: VirtualSlice,
    rows_meta: Vec<VirtualRowMeta>,
    offset_50k: u32,
    offset_end: u32,
    page_up_y: u32,
    page_down_y: u32,
    current_scroll_y: u32,
    variable_heights: bool,
}

#[component]
pub(crate) fn Stream100kPanel(is_mobile: Prop<bool>) -> impl View {
    let store = use_studio();
    let is_mobile = is_mobile.into_copy();
    let scroll_jump = LocalSignal::new((0.0f32, 0u32));
    let request_viewport_scroll = move |y: f32| {
        let next_seq = scroll_jump
            .with_untracked(|s| s.1)
            .wrapping_add(1)
            .max(1);
        scroll_jump.set((y, next_seq));
    };

    let engine_cell = untrack(|| {
        let density = store.style.with(|s| s.config.density);
        store.stream.with(|st| {
            Rc::new(RefCell::new(StreamVirtualEngine::new(
                DEFAULT_STREAM_ROW_COUNT,
                density,
                st.state.variable_heights,
                &st.state.expanded_rows,
            )))
        })
    });

    let snap: Memo<StreamSnapshot> = Memo::new(move || {
        let density = store.style.with(|s| s.config.density);
        let stream = store.stream.with(|st| st.state.clone());
        let viewport_h = stream.viewport_height.max(180) as f64;
        let mut eng = engine_cell.borrow_mut();
        eng.sync_config(density, stream.variable_heights, &stream.expanded_rows);
        let win = eng.slice(stream.scroll_offset_y as f64, viewport_h, stream.overscan);
        let rows_meta: Vec<VirtualRowMeta> = (win.start..win.end).map(|i| eng.row_meta(i)).collect();
        let page_step = (viewport_h * 0.85).round().max(120.0) as u32;
        let current_scroll_y = win.clamped_scroll_offset as u32;
        let max_scroll_y = win
            .total_height_px
            .saturating_sub(viewport_h as u64)
            .min(u32::MAX as u64) as u32;
        StreamSnapshot {
            window: win,
            rows_meta,
            offset_50k: eng.offset_for_row(50_000),
            offset_end: eng.offset_for_row(99_999),
            page_up_y: current_scroll_y.saturating_sub(page_step),
            page_down_y: current_scroll_y.saturating_add(page_step).min(max_scroll_y),
            current_scroll_y,
            variable_heights: stream.variable_heights,
        }
    });

    let accent_jump_btn = move || {
        let s = use_studio_style();
        TypedStyle::new()
            .flex_1()
            .height_px(26.0)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .bg(s.t.status.accent.subtle)
            .radius(s.m.pill_radius as f32)
            .border(1.0, s.control(true).color)
    };
    let page_btn = move || {
        let s = use_studio_style();
        TypedStyle::new()
            .width_px(34.0)
            .height_px(26.0)
            .flex_shrink(0.0)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .bg(s.t.surface.subtle)
            .radius(s.m.pill_radius as f32)
            .framed(s.control(false))
    };

    let viewport_attrs = data_attrs_effect(move || {
        snap.with(|sp| {
            [
                ("virtual-top-spacer", sp.window.top_spacer_px.to_string()),
                (
                    "virtual-bottom-spacer",
                    sp.window.bottom_spacer_px.to_string(),
                ),
                (
                    "virtual-total-height",
                    sp.window.total_height_px.to_string(),
                ),
                (
                    "virtual-rendered-count",
                    sp.window.visible_count.to_string(),
                ),
                ("virtual-scroll-y", sp.current_scroll_y.to_string()),
            ]
        })
    });

    (
        view! {
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .gap(5.0)
                        .framed(s.row())
                },
            ) {
                Node(
                    test_id: "stream-jump-top",
                    with: pressable_mod(),
                    style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .flex_1()
                            .height_px(26.0)
                            .justify_content(FlexJustify::Center)
                            .align_items(FlexAlign::Center)
                            .bg(s.t.surface.base)
                            .radius(s.m.pill_radius as f32)
                            .framed(s.control(false))
                    },
                    on_press: move |_| {
                        store.update(|st| st.set_stream_scroll_offset(0));
                        request_viewport_scroll(0.0);
                    },
                ) {
                    Text(
                        "#0",
                        style: move || text_style(use_studio_style().t.text.primary, 10.0),
                    )
                }
                Node(
                    test_id: "stream-jump-50k",
                    with: pressable_mod(),
                    style: accent_jump_btn,
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.offset_50k));
                        store.update(|st| st.set_stream_scroll_offset(y));
                        request_viewport_scroll(0.0);
                    },
                ) {
                    Text(
                        "#50k",
                        style: move || text_style(use_studio_style().t.text.link, 10.0),
                    )
                }
                Node(
                    test_id: "stream-jump-end",
                    with: pressable_mod(),
                    style: accent_jump_btn,
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.offset_end));
                        store.update(|st| st.set_stream_scroll_offset(y));
                        request_viewport_scroll(99_999.0);
                    },
                ) {
                    Text(
                        "#99,999",
                        style: move || text_style(use_studio_style().t.text.link, 10.0),
                    )
                }
                Node(
                    test_id: "stream-page-up",
                    with: pressable_mod(),
                    style: page_btn,
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.page_up_y));
                        store.update(|st| st.set_stream_scroll_offset(y));
                    },
                ) {
                    Text(
                        "Up",
                        style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                    )
                }
                Node(
                    test_id: "stream-page-down",
                    with: pressable_mod(),
                    style: page_btn,
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.page_down_y));
                        store.update(|st| st.set_stream_scroll_offset(y));
                    },
                ) {
                    Text(
                        "Dn",
                        style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                    )
                }
                Node(
                    test_id: "stream-toggle-heights",
                    with: pressable_mod(),
                    style: move || {
                        let s = use_studio_style();
                        let var_h = snap.with(|sp| sp.variable_heights);
                        TypedStyle::new()
                            .width_px(48.0)
                            .height_px(26.0)
                            .flex_shrink(0.0)
                            .justify_content(FlexJustify::Center)
                            .align_items(FlexAlign::Center)
                            .bg(s.control_bg(var_h))
                            .radius(s.m.pill_radius as f32)
                            .framed(s.control(var_h))
                    },
                    on_press: move |_| store.update(|st| st.toggle_stream_variable_heights()),
                ) {
                    Text(
                        move || {
                            if snap.with(|sp| sp.variable_heights) {
                                "Var H"
                            } else {
                                "Fix H"
                            }
                        },
                        style: move || {
                            let s = use_studio_style();
                            let var_h = snap.with(|sp| sp.variable_heights);
                            text_style(
                                if var_h { s.t.text.link } else { s.t.text.secondary },
                                10.0,
                            )
                        },
                    )
                }
            }
        },
        view! {
            Node(
                test_id: "stream-window-readout",
                style: move || {
                    let s = use_studio_style();
                    row_between()
                        .padding_xy(9.0, 5.0)
                        .bg(s.t.surface.base)
                        .radius(s.m.button_radius as f32)
                        .framed(s.card())
                },
            ) {
                Text(
                    move || {
                        let mobile = is_mobile.get();
                        snap.with(|sp| {
                            let mode_lbl = if sp.variable_heights {
                                "Fenwick VarH"
                            } else {
                                "O(1) FixedH"
                            };
                            let last = sp.window.end.saturating_sub(1);
                            if mobile {
                                format!(
                                    "#{}-#{last} / 100k | {} rows | {mode_lbl}",
                                    sp.window.start, sp.window.visible_count
                                )
                            } else {
                                format!(
                                    "Rows #{}..#{last} / 100,000 | Mounted: {} | Y={}px / {}px | {mode_lbl}",
                                    sp.window.start,
                                    sp.window.visible_count,
                                    sp.window.clamped_scroll_offset as u64,
                                    sp.window.total_height_px
                                )
                            }
                        })
                    },
                    style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                )
            }
        },
        // O(viewport) recycled-slot container: mounts ONLY `[start..end)` keyed by `slot_idx`
        // with exact 1:1 row pitch (`gap: 0px`) and zero node churn across 100,000-row jumps.
        view! {
            Node(
                test_id: "stream-viewport",
                with: (
                    table_effect(scroll_jump, |tx, node, &(y, seq)| {
                        let sc = tx.edit::<Scroll>(node);
                        if seq != 0 {
                            let _ = sc.requested_scroll_y(Some(y)).requested_scroll_seq(seq);
                        }
                    }),
                    viewport_attrs,
                ),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_col()
                        .gap(0.0)
                        .framed(s.row())
                },
            ) {
                {For::new(
                    move || {
                        snap.with(|sp| {
                            sp.rows_meta
                                .iter()
                                .copied()
                                .enumerate()
                                .collect::<Vec<_>>()
                        })
                    },
                    |(slot_idx, _)| *slot_idx,
                    move |row_sig| {
                        view! {
                            Node(
                                test_id: move || {
                                    format!("stream-row-{}", row_sig.with(|(_, r)| r.index))
                                },
                                with: pressable_mod(),
                                style: move || {
                                    let s = use_studio_style();
                                    row_sig.with(|(_, r)| {
                                        let row_bg = if r.is_expanded {
                                            s.t.status.accent.subtle
                                        } else {
                                            s.stripe(r.index)
                                        };
                                        let rbc = if r.is_expanded && !s.xray() {
                                            s.t.status.accent.text
                                        } else {
                                            s.list_row_border()
                                        };
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .height_px(r.height_px as f32)
                                            .flex_shrink(0.0)
                                            .flex_col()
                                            .justify_content(FlexJustify::Center)
                                            .padding_x(9.0)
                                            .gap(2.0)
                                            .bg(row_bg)
                                            .radius(s.m.pill_radius as f32)
                                            .border(1.0, rbc)
                                    })
                                },
                                on_press: move |_| {
                                    let row_idx = untrack(|| row_sig.with(|(_, r)| r.index));
                                    store.update(|st| st.toggle_stream_row_expanded(row_idx));
                                },
                            ) {
                                Node(
                                    style: TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center),
                                ) {
                                    Text(
                                        move || {
                                            row_sig.with(|(_, r)| {
                                                format!(
                                                    "[{}] STR-{:05} {} {}",
                                                    r.priority.label(),
                                                    r.issue_number,
                                                    r.verb,
                                                    r.subject
                                                )
                                            })
                                        },
                                        style: move || {
                                            text_style(use_studio_style().t.text.primary, 10.0)
                                        },
                                    )
                                    Text(
                                        move || {
                                            let mobile = is_mobile.get();
                                            row_sig.with(|(_, r)| {
                                                if mobile {
                                                    format!("{} | {}px", r.author, r.height_px)
                                                } else {
                                                    format!(
                                                        "{} | {} | {}us | {}px",
                                                        r.author, r.tag, r.latency_us, r.height_px
                                                    )
                                                }
                                            })
                                        },
                                        style: move || {
                                            text_style(use_studio_style().t.text.tertiary, 9.0)
                                        },
                                    )
                                }
                                {Show::new(
                                    move || row_sig.with(|(_, r)| r.is_expanded),
                                    move || {
                                        view! {
                                            Text(
                                                move || row_sig.with(|(_, r)| r.detail),
                                                style: move || {
                                                    text_style(
                                                        use_studio_style().t.text.secondary,
                                                        10.0,
                                                    )
                                                },
                                            )
                                        }
                                    },
                                )}
                            }
                        }
                    },
                )}
            }
        },
    )
}
