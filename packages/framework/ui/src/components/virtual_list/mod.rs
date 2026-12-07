//! High-performance virtualized list engine (`HeightsRevision`, `FenwickHeightTree`, `RowHeights`,
//! `VirtualListState`, and [`VirtualList`]) supporting 100,000+ uniform or variable-height rows
//! in strictly O(log N) prefix-sum/lower-bound time and O(viewport) rendered DOM nodes.

mod engine;
mod fenwick;
mod grid;
mod grid_state;
mod state;
mod sticky;

pub use engine::{HeightsRevision, RowHeights};
pub use fenwick::FenwickHeightTree;
pub use grid::VirtualGrid;
pub use grid_state::{
    columns_for_width, resolve_grid_row_heights, VirtualGridSlice, VirtualGridState,
};
pub use state::{ScrollAlign, VirtualListState, VirtualSlice};
pub use sticky::{compute_sticky_header, StickyHeaderState};

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
use nativeview_reactive::{
    batch, create_effect, untrack, Callback, LocalSignal, Memo, ReadSignal, Signal, StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Display, Overflow, OverflowAnchor, Position, Scroll, ScrollAxes,
    Transform,
};
use nativeview_view::{
    component, table_effect, AnyView, AriaProps, ForKeyed, IntoAnyView, ModifierList, Node,
    OptProp, OptTextProp, Prop, ScrollProps,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;
use engine::{clamp_scroll, sanitize_extent};
use state::compute_handle_key;

#[inline]
pub(crate) fn next_nonzero_seq(seq: u32) -> u32 {
    let next = seq.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

pub(crate) use engine::{clamp_scroll as virtual_clamp_scroll, sanitize_extent as virtual_sanitize_extent};
pub(crate) use state::compute_scroll_to_index as virtual_scroll_to_index;

/// Shared fixed-viewport scroll container style used by virtualized widgets (`VirtualList`,
/// `VirtualGrid`, `TreeView`) so dynamic-type text guards stay localized to `virtual_list`.
pub(crate) fn virtual_viewport_style(vp: f64, extra: Option<&TypedStyle>) -> TypedStyle {
    let theme = use_theme();
    let base = TypedStyle::new()
        .width_pct(100.0)
        .height_px(vp.max(1.0) as f32)
        .flex_col()
        .surface(TypedSurfaceStyle {
            background: theme.surface.base,
            border_width: 1.0,
            border_color: theme.border.default,
            border_radius: theme.radius.md,
            opacity: 1.0,
            box_shadow: None,
        });
    base.merge_opt(extra)
        .overflow_anchor(OverflowAnchor::None)
}

/// Shared virtual top/bottom spacer node backed by a reactive pixel height closure.
pub(crate) fn virtual_spacer_node(test_id: String, height_fn: impl Fn() -> f32 + 'static) -> Node {
    Node::new().test_id(test_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(height_fn())
            .flex_shrink(0.0)
    })
}

/// Shared base row geometry style for fixed-slot virtualized rows.
#[inline]
pub(crate) fn virtual_row_base_style(row_h: f32) -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .height_px(row_h)
        .flex_shrink(0.0)
        .flex_row()
        .align_items(FlexAlign::Center)
}

/// Non-reactive geometry sync snapshot tracked in a `StoredValue` so height/viewport change checks
/// never trigger redundant subscriber notifications.
#[derive(Debug, Clone, Copy, PartialEq)]
struct GeometrySyncState {
    last_revision: HeightsRevision,
    last_len: usize,
    last_viewport: f64,
    last_overscan: usize,
    last_prop_seq: u32,
    last_prepend_token: u64,
}

/// High-performance virtualized scroll list rendering only the visible slice plus overscan via
/// [`ForKeyed::range`], framed by `top_spacer` and `bottom_spacer` views and wired for keyboard
/// navigation and controlled one-shot programmatic scrolling (`scroll_to_offset` + `scroll_seq`).
///
/// Accepts a parent `LocalSignal<RowHeights>`, `ReadSignal<RowHeights>`, `Memo<RowHeights>`, or
/// plain `RowHeights` via [`Prop<RowHeights>`] without cloning `RowHeights` (keeping
/// `Arc::strong_count == 1` for 0-alloc in-place `set_row_height` mutations).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VirtualList(
    heights: Prop<RowHeights>,
    viewport_height: Prop<f32>,
    #[prop(into)] render_row: Callback<(usize, ReadSignal<bool>), AnyView>,
    #[prop(default = 3)] overscan: Prop<usize>,
    #[prop(default)] initial_scroll_offset: f32,
    #[prop(default)] initial_selected: OptProp<usize>,
    #[prop(default)] scroll_to_offset: OptProp<f32>,
    #[prop(default)] scroll_seq: Prop<u32>,
    /// Optional one-shot Layer-2 prepend/above-fold height compensation `(token, delta_px)`.
    /// When `token != 0` changes and `scroll_offset > 0.0`, shifts `scroll_offset`,
    /// `requested_scroll_y`, and `requested_scroll_seq` atomically in the same render commit.
    #[prop(default)] prepend_anchor: OptProp<(u64, i64)>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<usize>>,
    /// Optional sorted slice of section-header row indices pinned at the top of the viewport with
    /// smooth push-out as the next section header collides (requires `render_sticky_header`).
    #[prop(default)] sticky_headers: OptProp<Arc<[usize]>>,
    /// Renders the pinned sticky section header for `(section_index, row_index)`.
    #[prop(optional, strip_option, into)] render_sticky_header: Option<Callback<(usize, usize), AnyView>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl nativeview_view::View {
    let heights = heights.into_copy();
    let viewport_height = viewport_height.into_copy();
    let overscan = overscan.into_copy();
    let initial_selected = initial_selected.into_copy();
    let scroll_to_offset = scroll_to_offset.into_copy();
    let scroll_seq = scroll_seq.into_copy();
    let prepend_anchor = prepend_anchor.into_copy();
    let sticky_headers = sticky_headers.into_copy();
    let nv_style = nv_style.into_copy();

    let base_id: std::rc::Rc<str> = untrack(|| {
        test_id
            .get()
            .unwrap_or(std::borrow::Cow::Borrowed("nv-virtual-list"))
            .as_ref()
            .into()
    });
    let top_spacer_id = format!("{base_id}-top-spacer");
    let bottom_spacer_id = format!("{base_id}-bottom-spacer");

    let (init_scroll, init_sel, init_req, init_sync) = untrack(|| {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let seq = scroll_seq.get();
        let target = scroll_to_offset.get();
        let init_s = initial_selected.get();
        let prep_tok = prepend_anchor.get().map_or(0, |(tok, _)| tok);
        heights.with(|h| {
            let len = h.len();
            let scroll = clamp_scroll(
                f64::from(target.unwrap_or(initial_scroll_offset)),
                h.total_height(),
                vp,
            );
            let req_seq = if seq != 0 || scroll > 0.0 { 1 } else { 0 };
            let req_y = (req_seq != 0).then_some(scroll as f32);
            let sel = init_s.and_then(|s| (len > 0).then(|| s.min(len - 1)));
            (
                scroll,
                sel,
                (req_y, req_seq),
                GeometrySyncState {
                    last_revision: h.revision(),
                    last_len: len,
                    last_viewport: vp,
                    last_overscan: ov,
                    last_prop_seq: seq,
                    last_prepend_token: prep_tok,
                },
            )
        })
    });

    let scroll_offset = Signal::new(init_scroll);
    let selected_index = LocalSignal::new(init_sel);
    let requested_scroll = LocalSignal::new(init_req);
    let sync_state = StoredValue::new(init_sync);

    // Geometry, controlled `scroll_seq`, and Layer-2 `prepend_anchor` sync effect.
    create_effect(move || {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let seq = scroll_seq.get();
        let target = scroll_to_offset.get();
        let prep = prepend_anchor.get();
        let init_s = initial_selected.get();

        let (cur_rev, cur_len, total_h) =
            heights.with(|h| (h.revision(), h.len(), h.total_height()));

        let update = sync_state.with_mut(|sync| {
            let geom_changed = sync.last_revision != cur_rev
                || sync.last_len != cur_len
                || (sync.last_viewport - vp).abs() > f64::EPSILON
                || sync.last_overscan != ov;
            if seq == 0 && sync.last_prop_seq != 0 {
                sync.last_prop_seq = 0;
            }
            let prop_jump = seq != 0 && seq != sync.last_prop_seq;
            if prep.is_none_or(|(tok, _)| tok == 0) && sync.last_prepend_token != 0 {
                sync.last_prepend_token = 0;
            }
            let prepend_shift =
                prep.and_then(|(tok, delta_px)| (tok != 0 && tok != sync.last_prepend_token).then_some((tok, delta_px)));

            if !geom_changed && !prop_jump && prepend_shift.is_none() {
                return None;
            }

            sync.last_revision = cur_rev;
            sync.last_len = cur_len;
            sync.last_viewport = vp;
            sync.last_overscan = ov;

            let cur_scroll = untrack(|| scroll_offset.get());
            let cur_sel = untrack(|| selected_index.get());
            let (cur_req_y, cur_req_seq) = untrack(|| requested_scroll.get());

            let mut next_scroll = clamp_scroll(cur_scroll, total_h, vp);
            let mut next_req_y = cur_req_y;
            let mut next_req_seq = cur_req_seq;

            if prop_jump {
                sync.last_prop_seq = seq;
                if let Some((tok, _)) = prepend_shift {
                    sync.last_prepend_token = tok;
                }
                if let Some(t) = target {
                    next_scroll = clamp_scroll(f64::from(t), total_h, vp);
                    next_req_y = Some(next_scroll as f32);
                    next_req_seq = next_nonzero_seq(cur_req_seq);
                }
            } else if let Some((tok, delta_px)) = prepend_shift {
                sync.last_prepend_token = tok;
                if cur_scroll > 0.0 && delta_px != 0 {
                    let t = (cur_scroll + (delta_px as f64)).max(0.0);
                    next_scroll = clamp_scroll(t, total_h, vp);
                    next_req_y = Some(next_scroll as f32);
                    next_req_seq = next_nonzero_seq(cur_req_seq);
                }
            }

            let clamped_sel = if prop_jump && init_s.is_some() {
                init_s.and_then(|s| (cur_len > 0).then(|| s.min(cur_len - 1)))
            } else {
                cur_sel.and_then(|s| (cur_len > 0).then(|| s.min(cur_len - 1)))
            };

            Some((
                cur_scroll,
                next_scroll,
                cur_sel,
                clamped_sel,
                (cur_req_y, cur_req_seq),
                (next_req_y, next_req_seq),
            ))
        });

        if let Some((cur_scroll, next_scroll, cur_sel, clamped_sel, cur_req, next_req)) = update {
            batch(|| {
                if (next_scroll - cur_scroll).abs() > f64::EPSILON {
                    scroll_offset.set(next_scroll);
                }
                if clamped_sel != cur_sel {
                    selected_index.set(clamped_sel);
                }
                if next_req != cur_req {
                    requested_scroll.set(next_req);
                }
            });
        }
    });

    let slice_memo = Memo::new(move || {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let off = scroll_offset.get();
        heights.with(|h| h.slice(off, vp, ov))
    });

    let row_base_id = base_id.clone();
    let rows = ForKeyed::range(
        move || {
            let s = slice_memo.get();
            s.start..s.end
        },
        move |idx| {
            let is_selected = Memo::new(move || selected_index.get() == Some(idx));
            let row_height = Memo::new(move || {
                heights.with(|h| if idx < h.len() { h.row_height(idx) } else { 0 })
            });
            let row_tid = format!("{row_base_id}-row-{idx}");
            let content = render_row.call((idx, is_selected.read_only()));

            Node::new()
                .test_id(row_tid)
                .with(
                    // Selectable rows driven by Up / Down: a `listbox` of `option`s (`aria-selected`
                    // is invalid on `listitem`; TV spatial navigation hands it the vertical arrows).
                    AriaProps::new()
                        .role(AriaRole::Option)
                        .selected(move || {
                            Some(if is_selected.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().tab_index(move || {
                    Some(if is_selected.get() { 0i16 } else { -1i16 })
                }))
                .style(move || {
                    let theme = use_theme();
                    let sel = is_selected.get();
                    let row_h = row_height.get() as f32;
                    let row_bg = if sel {
                        theme.surface.subtle
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    with_pressable_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(row_h)
                            .flex_shrink(0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .surface(TypedSurfaceStyle {
                                background: row_bg,
                                border_width: 1.0,
                                border_color: if sel {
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
                    )
                })
                .on_press(move |_| {
                    if untrack(|| selected_index.get()) != Some(idx) {
                        selected_index.set(Some(idx));
                    }
                    if let Some(handler) = on_select {
                        let _ = handler.try_call(idx);
                    }
                })
                .child(content)
        },
    );

    let top_spacer = Node::new().test_id(top_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(slice_memo.with(|s| s.top_spacer_px as f32))
            .flex_shrink(0.0)
    });

    let bottom_spacer = Node::new().test_id(bottom_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(slice_memo.with(|s| s.bottom_spacer_px as f32))
            .flex_shrink(0.0)
    });

    let scroll_node = Node::new()
        .test_id(base_id.to_string())
        .with(InteractionProps::new().tab_index(Some(0i16)))
        .with(
            AriaProps::new()
                .role(AriaRole::ListBox)
                .label(accessibility_label),
        )
        .with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                // Layer 2 (`prepend_anchor` / spacer math) is the single scroll-anchoring
                // authority; disable browser/Layer-1 CSS scroll anchoring to prevent
                // double-compensation.
                .overflow_anchor(OverflowAnchor::None),
        )
        .with(table_effect(
            move || requested_scroll.get(),
            |tx, node, &(req_y, req_seq)| {
                tx.edit::<Scroll>(node)
                    .requested_scroll_y(req_y)
                    .requested_scroll_seq(req_seq);
            },
        ))
        .with(with)
        .style(move || {
            let theme = use_theme();
            let vp = sanitize_extent(f64::from(viewport_height.get()));
            let base = TypedStyle::new()
                .width_pct(100.0)
                .height_px(vp.max(1.0) as f32)
                .flex_col()
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            nv_style
                .with(|extra| base.merge_opt(extra.as_ref()))
                .overflow_anchor(OverflowAnchor::None)
        })
        .on_scroll(move |cx| {
            let y = f64::from(cx.event().y());
            let vp = untrack(|| sanitize_extent(f64::from(viewport_height.get())));
            let next = untrack(|| heights.with(|h| clamp_scroll(y, h.total_height(), vp)));
            if (untrack(|| scroll_offset.get()) - next).abs() > f64::EPSILON {
                scroll_offset.set(next);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let outcome = untrack(|| {
                let cur_scroll = scroll_offset.get();
                let cur_sel = selected_index.get();
                let vp = sanitize_extent(f64::from(viewport_height.get()));
                heights.with(|h| compute_handle_key(h, cur_scroll, vp, cur_sel, cx.event().key()))
            });
            if let Some((next_idx, next_scroll)) = outcome {
                batch(|| {
                    selected_index.set(Some(next_idx));
                    if (untrack(|| scroll_offset.get()) - next_scroll).abs() > f64::EPSILON {
                        scroll_offset.set(next_scroll);
                        let (_, cur_seq) = untrack(|| requested_scroll.get());
                        requested_scroll.set((Some(next_scroll as f32), next_nonzero_seq(cur_seq)));
                    }
                });
                if let Some(handler) = on_select {
                    let _ = handler.try_call(next_idx);
                }
            }
        })
        .child((top_spacer, rows, bottom_spacer));

    let Some(render_sticky) = render_sticky_header else {
        return scroll_node.into_any_view();
    };

    let sticky_state = Memo::new(move || {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let off = scroll_offset.get();
        sticky_headers.with(|hdrs| {
            let hdrs = hdrs.as_deref()?;
            heights.with(|h| compute_sticky_header(h, hdrs, off, vp))
        })
    });
    let active_section_key = Memo::new(move || sticky_state.get().map(|s| (s.section_index, s.row_index)));
    let sticky_tid = format!("{base_id}-sticky-header");
    let sticky_wrapper_tid = format!("{base_id}-sticky-wrapper");

    let sticky_content = ForKeyed::new(
        move || active_section_key.get().into_iter().collect::<Vec<_>>(),
        move |(section_idx, row_idx)| render_sticky.call((section_idx, row_idx)),
    );

    let sticky_overlay = Node::new()
        .test_id(sticky_tid)
        .style(move || {
            let st = sticky_state.get();
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .z_index(1);
            match st {
                Some(s) => base.height_px(s.header_height_px as f32),
                None => base.display(Display::None),
            }
        })
        .with(table_effect(
            move || sticky_state.get().map_or(0.0, |s| s.translate_y_px),
            |tx, node, &ty| {
                tx.edit::<Transform>(node).translate_y(ty);
            },
        ))
        .child(sticky_content);

    Node::new()
        .test_id(sticky_wrapper_tid)
        .style(move || {
            let vp = sanitize_extent(f64::from(viewport_height.get()));
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(vp.max(1.0) as f32)
                .position(Position::Relative)
                .overflow(Overflow::Hidden)
        })
        .child((scroll_node, sticky_overlay))
        .into_any_view()
}
