//! High-performance virtualized list engine (`HeightsRevision`, `FenwickHeightTree`, `RowHeights`,
//! `VirtualListState`, and [`VirtualList`]) supporting 100,000+ uniform or variable-height rows
//! in strictly O(log N) prefix-sum/lower-bound time and O(viewport) rendered DOM nodes.

mod engine;
mod fenwick;
mod state;

pub use engine::{HeightsRevision, RowHeights};
pub use fenwick::FenwickHeightTree;
pub use state::{ScrollAlign, VirtualListState, VirtualSlice};

use dioxus_core::{Callback, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::{CopyValue, ReadSignal};
use nve_abi::{ColorRgba, FlexAlign};
use nve_dioxus::prelude::*;

use crate::components::interactive::with_pressable_states;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;
use engine::{clamp_scroll, sanitize_extent};
use state::compute_handle_key;

#[inline]
fn next_nonzero_seq(seq: u32) -> u32 {
    let next = seq.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// Lightweight scalar view state stored inside [`VirtualList`]. Never holds a `RowHeights` clone,
/// keeping a parent-owned `Signal<RowHeights>` at `Arc::strong_count == 1` so in-place
/// `set_row_height` updates perform zero copy-on-write allocations.
#[derive(Debug, Clone, Copy, PartialEq)]
struct VirtualViewState {
    scroll_offset: f64,
    selected_index: Option<usize>,
    requested_scroll_y: Option<f32>,
    requested_scroll_seq: u32,
}

/// Non-reactive geometry sync snapshot tracked in a `CopyValue` so height/viewport change checks
/// never trigger redundant subscriber notifications during render.
#[derive(Debug, Clone, Copy, PartialEq)]
struct GeometrySyncState {
    last_revision: HeightsRevision,
    last_len: usize,
    last_viewport: f64,
    last_overscan: usize,
    last_prop_seq: u32,
    last_prepend_token: u64,
}

/// High-performance virtualized scroll list rendering only the visible slice plus overscan,
/// framed by `top_spacer` and `bottom_spacer` views and wired for keyboard navigation and
/// controlled one-shot programmatic scrolling (`scroll_to_offset` + `scroll_seq`).
///
/// Accepts either a parent `Signal<RowHeights>` (zero-copy reactive subscription with in-place
/// `set_row_height` updates) or a plain `RowHeights` value via [`ReadSignal<RowHeights>`].
#[component]
pub fn VirtualList(
    heights: ReadSignal<RowHeights>,
    viewport_height: f32,
    render_row: Callback<(usize, bool), Element>,
    #[props(default = 3)] overscan: usize,
    #[props(default)] initial_scroll_offset: f32,
    #[props(default)] initial_selected: Option<usize>,
    #[props(default)] scroll_to_offset: Option<f32>,
    #[props(default)] scroll_seq: u32,
    /// Optional one-shot Layer-2 prepend/above-fold height compensation `(token, delta_px)`.
    /// When `token != 0` changes and `scroll_offset > 0.0`, shifts `scroll_offset`,
    /// `requested_scroll_y`, and `requested_scroll_seq` atomically in the same render commit.
    #[props(default)] prepend_anchor: Option<(u64, i64)>,
    #[props(default)] on_select: Option<EventHandler<usize>>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let sanitized_vp = sanitize_extent(f64::from(viewport_height));

    let mut view_state = use_signal(|| {
        let h = heights.peek();
        let len = h.len();
        let init_scroll = clamp_scroll(
            f64::from(scroll_to_offset.unwrap_or(initial_scroll_offset)),
            h.total_height(),
            sanitized_vp,
        );
        let init_req_seq = if scroll_seq != 0 || init_scroll > 0.0 {
            1
        } else {
            0
        };
        VirtualViewState {
            scroll_offset: init_scroll,
            selected_index: initial_selected.and_then(|sel| (len > 0).then(|| sel.min(len - 1))),
            requested_scroll_y: (init_req_seq != 0).then_some(init_scroll as f32),
            requested_scroll_seq: init_req_seq,
        }
    });

    let mut sync_state = dioxus_core::use_hook(|| {
        let h = heights.peek();
        CopyValue::new(GeometrySyncState {
            last_revision: h.revision(),
            last_len: h.len(),
            last_viewport: sanitized_vp,
            last_overscan: overscan,
            last_prop_seq: scroll_seq,
            last_prepend_token: prepend_anchor.map_or(0, |(tok, _)| tok),
        })
    });

    let base_id = test_id.as_deref().unwrap_or("nve-virtual-list");
    let top_spacer_id = format!("{base_id}-top-spacer");
    let bottom_spacer_id = format!("{base_id}-bottom-spacer");

    let (slice, rows, req_y, req_seq) = {
        // Subscribe to parent `ReadSignal<RowHeights>` without cloning `RowHeights` or `Arc`.
        let h = heights.read();
        let cur_rev = h.revision();
        let cur_len = h.len();
        let total_h = h.total_height();

        let (scroll_offset, selected_index, req_y, req_seq) = {
            let cur_vs = *view_state.read();
            let mut sync = sync_state.write();
            let geom_changed = sync.last_revision != cur_rev
                || sync.last_len != cur_len
                || (sync.last_viewport - sanitized_vp).abs() > f64::EPSILON
                || sync.last_overscan != overscan;
            if scroll_seq == 0 && sync.last_prop_seq != 0 {
                sync.last_prop_seq = 0;
            }
            let prop_jump = scroll_seq != 0 && scroll_seq != sync.last_prop_seq;
            if prepend_anchor.is_none_or(|(tok, _)| tok == 0) && sync.last_prepend_token != 0 {
                sync.last_prepend_token = 0;
            }
            let prepend_shift = prepend_anchor.and_then(|(tok, delta_px)| {
                (tok != 0 && tok != sync.last_prepend_token).then_some((tok, delta_px))
            });

            if geom_changed || prop_jump || prepend_shift.is_some() {
                sync.last_revision = cur_rev;
                sync.last_len = cur_len;
                sync.last_viewport = sanitized_vp;
                sync.last_overscan = overscan;

                let mut next_scroll = clamp_scroll(cur_vs.scroll_offset, total_h, sanitized_vp);
                let mut next_req_y = cur_vs.requested_scroll_y;
                let mut next_req_seq = cur_vs.requested_scroll_seq;
                if prop_jump {
                    sync.last_prop_seq = scroll_seq;
                    if let Some((tok, _)) = prepend_shift {
                        sync.last_prepend_token = tok;
                    }
                    if let Some(target) = scroll_to_offset {
                        next_scroll = clamp_scroll(f64::from(target), total_h, sanitized_vp);
                        next_req_y = Some(next_scroll as f32);
                        next_req_seq = next_nonzero_seq(cur_vs.requested_scroll_seq);
                    }
                } else if let Some((tok, delta_px)) = prepend_shift {
                    sync.last_prepend_token = tok;
                    if cur_vs.scroll_offset > 0.0 && delta_px != 0 {
                        let target = (cur_vs.scroll_offset + (delta_px as f64)).max(0.0);
                        next_scroll = clamp_scroll(target, total_h, sanitized_vp);
                        next_req_y = Some(next_scroll as f32);
                        next_req_seq = next_nonzero_seq(cur_vs.requested_scroll_seq);
                    }
                }
                let clamped_sel = if prop_jump && initial_selected.is_some() {
                    initial_selected.and_then(|sel| (cur_len > 0).then(|| sel.min(cur_len - 1)))
                } else {
                    cur_vs
                        .selected_index
                        .and_then(|sel| (cur_len > 0).then(|| sel.min(cur_len - 1)))
                };
                if (next_scroll - cur_vs.scroll_offset).abs() > f64::EPSILON
                    || clamped_sel != cur_vs.selected_index
                    || next_req_seq != cur_vs.requested_scroll_seq
                    || next_req_y != cur_vs.requested_scroll_y
                {
                    let mut vs = view_state.write_unchecked();
                    vs.scroll_offset = next_scroll;
                    vs.selected_index = clamped_sel;
                    vs.requested_scroll_y = next_req_y;
                    vs.requested_scroll_seq = next_req_seq;
                }
                (next_scroll, clamped_sel, next_req_y, next_req_seq)
            } else {
                (
                    cur_vs.scroll_offset,
                    cur_vs.selected_index,
                    cur_vs.requested_scroll_y,
                    cur_vs.requested_scroll_seq,
                )
            }
        };

        let slice = h.slice(scroll_offset, sanitized_vp, overscan);
        let mut rows = Vec::with_capacity(slice.visible_count);

        for idx in slice.start..slice.end {
            let is_selected = selected_index == Some(idx);
            let row_h = h.row_height(idx) as f32;
            let row_tid = format!("{base_id}-row-{idx}");
            let aria_selected = if is_selected { "true" } else { "false" };
            let row_bg = if is_selected {
                theme.surface.subtle
            } else {
                ColorRgba::TRANSPARENT
            };

            let row_style = with_pressable_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(row_h)
                    .flex_shrink(0.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .surface(TypedSurfaceStyle {
                        background: row_bg,
                        border_width: if is_selected { 1.0 } else { 0.0 },
                        border_color: if is_selected {
                            theme.border.focus
                        } else {
                            ColorRgba::TRANSPARENT
                        },
                        border_radius: 0.0,
                        opacity: 1.0,
                        box_shadow: None,
                    }),
                &theme,
                row_bg,
                false,
            );

            let content = render_row.call((idx, is_selected));
            rows.push(rsx! {
                pressable {
                    key: "{idx}",
                    test_id: "{row_tid}",
                    accessibility_role: "listitem",
                    aria_selected: "{aria_selected}",
                    tab_index: if is_selected { 0 } else { -1 },
                    nve_style: row_style,
                    onpress: move |_| {
                        if view_state.peek().selected_index != Some(idx) {
                            view_state.write().selected_index = Some(idx);
                        }
                        if let Some(handler) = on_select {
                            handler.call(idx);
                        }
                    },
                    {content}
                }
            });
        }

        (slice, rows, req_y, req_seq)
    };

    let scroll_style = TypedStyle::new()
        .width_pct(100.0)
        .height_px(sanitized_vp.max(1.0) as f32)
        .flex_col()
        .surface(TypedSurfaceStyle {
            background: theme.surface.base,
            border_width: 1.0,
            border_color: theme.border.default,
            border_radius: theme.radius.md,
            opacity: 1.0,
            box_shadow: None,
        })
        .merge_opt(nve_style.as_ref())
        // Layer 2 (`prepend_anchor` / spacer math) is the single scroll-anchoring authority;
        // disable browser/Layer-1 CSS scroll anchoring to prevent double-compensation.
        .overflow_anchor(OverflowAnchor::None);

    let top_style = TypedStyle::new()
        .width_pct(100.0)
        .height_px(slice.top_spacer_px as f32)
        .flex_shrink(0.0);

    let bottom_style = TypedStyle::new()
        .width_pct(100.0)
        .height_px(slice.bottom_spacer_px as f32)
        .flex_shrink(0.0);

    rsx! {
        scrollview {
            test_id: "{base_id}",
            accessibility_role: "list",
            accessibility_label: accessibility_label,
            tab_index: 0,
            requested_scroll_y: req_y,
            requested_scroll_seq: req_seq,
            nve_style: scroll_style,
            onscroll: move |ev: ScrollEvent| {
                let y = f64::from(ev.data().y);
                let next = {
                    let h = heights.peek();
                    clamp_scroll(y, h.total_height(), sanitized_vp)
                };
                if (view_state.peek().scroll_offset - next).abs() > f64::EPSILON {
                    view_state.write().scroll_offset = next;
                }
            },
            onkeydown: move |ev: KeyEvent| {
                let outcome = {
                    let cur_vs = *view_state.peek();
                    let h = heights.peek();
                    compute_handle_key(
                        &h,
                        cur_vs.scroll_offset,
                        sanitized_vp,
                        cur_vs.selected_index,
                        ev.data().key.as_str(),
                    )
                };
                if let Some((next_idx, next_scroll)) = outcome {
                    {
                        let mut vs = view_state.write();
                        vs.selected_index = Some(next_idx);
                        if (vs.scroll_offset - next_scroll).abs() > f64::EPSILON {
                            vs.scroll_offset = next_scroll;
                            vs.requested_scroll_y = Some(next_scroll as f32);
                            vs.requested_scroll_seq = next_nonzero_seq(vs.requested_scroll_seq);
                        }
                    }
                    if let Some(handler) = on_select {
                        handler.call(next_idx);
                    }
                }
            },
            view {
                test_id: "{top_spacer_id}",
                nve_style: top_style,
            }
            {rows.into_iter()}
            view {
                test_id: "{bottom_spacer_id}",
                nve_style: bottom_style,
            }
        }
    }
}
