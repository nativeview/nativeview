//! Virtualized 100,000-row Stream view (`ActiveView::Stream100k`) rendered in O(viewport).
//!
//! `Stream100kPanel` subscribes to the `stream` domain only and is backed by a cached
//! Fenwick-tree [`StreamVirtualEngine`] with recycled viewport slots (`slot_idx`), so
//! 100,000-row jumps and scroll events update ONLY the `~13` visible rows without touching
//! the sidebar or Studio panel.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{LocalSignal, Memo, untrack};
use nativeview_style::{cn, tw, TypedStyle};
use nativeview_tables::tables::Scroll;
use nativeview_view::{For, Prop, Show, View, component, table_effect, view};

use crate::ui::store::use_studio;
use crate::ui::style::{data_attrs_effect, pressable_mod, studio_control_class, use_studio_style};
use crate::virtual_list::{
    DEFAULT_STREAM_ROW_COUNT, StreamVirtualEngine, StreamWindow, VirtualRowMeta,
};

#[derive(Debug, Clone, PartialEq)]
struct StreamSnapshot {
    window: StreamWindow,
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

    let accent_jump_class =
        tw!("flex-1 h-[26px] justify-center items-center bg-accent rounded-full border border-accent-foreground");
    let page_btn_class =
        tw!("w-[34px] h-[26px] shrink-0 justify-center items-center bg-subtle rounded-full border border-border");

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
                class: "w-full shrink-0 flex-row gap-[5px]",
                style: move || use_studio_style().xray_row(),
            ) {
                Node(
                    test_id: "stream-jump-top",
                    with: pressable_mod(),
                    class: "flex-1 h-[26px] justify-center items-center bg-surface rounded-full border border-border",
                    style: move || use_studio_style().xray_control(),
                    on_press: move |_| {
                        store.update(|st| st.set_stream_scroll_offset(0));
                        request_viewport_scroll(0.0);
                    },
                ) {
                    Text("#0", class: "text-[10px] text-foreground")
                }
                Node(
                    test_id: "stream-jump-50k",
                    with: pressable_mod(),
                    class: accent_jump_class.clone(),
                    style: move || use_studio_style().xray_control(),
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.offset_50k));
                        store.update(|st| st.set_stream_scroll_offset(y));
                        request_viewport_scroll(0.0);
                    },
                ) {
                    Text("#50k", class: "text-[10px] text-accent-foreground")
                }
                Node(
                    test_id: "stream-jump-end",
                    with: pressable_mod(),
                    class: accent_jump_class,
                    style: move || use_studio_style().xray_control(),
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.offset_end));
                        store.update(|st| st.set_stream_scroll_offset(y));
                        request_viewport_scroll(99_999.0);
                    },
                ) {
                    Text("#99,999", class: "text-[10px] text-accent-foreground")
                }
                Node(
                    test_id: "stream-page-up",
                    with: pressable_mod(),
                    class: page_btn_class.clone(),
                    style: move || use_studio_style().xray_control(),
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.page_up_y));
                        store.update(|st| st.set_stream_scroll_offset(y));
                    },
                ) {
                    Text("Up", class: "text-[10px] text-muted-foreground")
                }
                Node(
                    test_id: "stream-page-down",
                    with: pressable_mod(),
                    class: page_btn_class,
                    style: move || use_studio_style().xray_control(),
                    on_press: move |_| {
                        let y = untrack(|| snap.with(|sp| sp.page_down_y));
                        store.update(|st| st.set_stream_scroll_offset(y));
                    },
                ) {
                    Text("Dn", class: "text-[10px] text-muted-foreground")
                }
                Node(
                    test_id: "stream-toggle-heights",
                    with: pressable_mod(),
                    class: move || {
                        let var_h = snap.with(|sp| sp.variable_heights);
                        cn((
                            studio_control_class(var_h, true),
                            tw!("w-12 h-[26px] shrink-0 justify-center items-center"),
                        ))
                    },
                    style: move || use_studio_style().xray_control(),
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
                        class: move || {
                            let var_h = snap.with(|sp| sp.variable_heights);
                            cn((
                                tw!("text-[10px]"),
                                if var_h {
                                    tw!("text-accent-foreground")
                                } else {
                                    tw!("text-muted-foreground")
                                },
                            ))
                        },
                    )
                }
            }
        },
        view! {
            Node(
                test_id: "stream-window-readout",
                class: "w-full shrink-0 flex-row justify-between items-center px-[9px] py-[5px] bg-surface rounded-md border border-border",
                style: move || use_studio_style().xray_card(),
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
                    class: "text-[10px] text-muted-foreground",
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
                class: "w-full flex-1 flex-col gap-0",
                style: move || use_studio_style().xray_row(),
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
                                class: move || {
                                    row_sig.with(|(_, r)| {
                                        cn((
                                            tw!("w-full shrink-0 flex-col justify-center px-[9px] gap-0.5 rounded-full border"),
                                            if r.is_expanded {
                                                tw!("bg-accent border-accent-foreground")
                                            } else if r.index.is_multiple_of(2) {
                                                tw!("bg-card border-border-subtle")
                                            } else {
                                                tw!("bg-sunken border-border-subtle")
                                            },
                                        ))
                                    })
                                },
                                style: move || {
                                    let h = row_sig.with(|(_, r)| r.height_px as f32);
                                    let mut st = TypedStyle::new().height_px(h);
                                    st.merge(&use_studio_style().xray_row());
                                    st
                                },
                                on_press: move |_| {
                                    let row_idx = untrack(|| row_sig.with(|(_, r)| r.index));
                                    store.update(|st| st.toggle_stream_row_expanded(row_idx));
                                },
                            ) {
                                Node(class: "w-full flex-row justify-between items-center") {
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
                                        class: "text-[10px] text-foreground",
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
                                        class: "text-[9px] text-muted-foreground",
                                    )
                                }
                                {Show::new(
                                    move || row_sig.with(|(_, r)| r.is_expanded),
                                    move || {
                                        view! {
                                            Text(
                                                move || row_sig.with(|(_, r)| r.detail),
                                                class: "text-[10px] text-muted-foreground",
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
