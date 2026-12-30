//! Headless dual-axis X×Y virtualized [`VirtualGrid2D`] component backed by
//! [`crate::Grid2DLayout`].

mod cells;
pub mod controller;
mod engine;
mod rows;

pub use controller::{Grid2DControllerConfig, VirtualGrid2DController};

use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_accessibility::TableSemantics;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, create_effect, untrack};
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    AriaRole, Interaction, Overflow, OverflowAnchor, Position, Scroll, ScrollAxes,
};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, ScrollProps, component,
    on_dispatch_batch_end, table_effect,
};

use crate::anchor::UserScrollState;
use crate::layout::{Axis, CellCoord, CellPin, InlineDirection, NavDirection, ScrollAlign};
use crate::view::aria::{AriaConfig, build_container_aria};
use crate::view::engine::types::ScrollCommand;
use crate::view::grid2d::cells::{CellRenderContext, build_cell_band, build_frozen_overlays};
use crate::view::grid2d::engine::CellBand;
use crate::view::hold::{FrozenBand, HoldAxis, hold};
use crate::view::measure::LayoutMark;
use crate::view::recycled::RecycledCell;
use crate::view::rendering::{RowContent, ScrollEdge};
use crate::view::pos_finite;
use crate::view::rows::key_to_nav_direction;
use crate::view::slot::on_scroll_settled;

/// Headless dual-axis X×Y virtualized 2D grid component backed by [`crate::Grid2DLayout`].
///
/// Mounts only `O(viewport_rows × viewport_cols)` cells while supporting frozen leading rows,
/// frozen leading columns, frozen corner cells, variable row heights and column widths, live
/// auto-measurement or programmatic resizing, `ScrollAxes::Both` with virtual extent hints, and
/// 2D keyboard navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VirtualGrid2D(
    /// Optional externally created [`VirtualGrid2DController`].
    #[prop(optional, strip_option)]
    controller: Option<VirtualGrid2DController>,
    /// Optional reactive total row count synchronized into the controller.
    #[prop(default)]
    row_count: OptProp<usize>,
    /// Optional reactive total column count synchronized into the controller.
    #[prop(default)]
    col_count: OptProp<usize>,
    /// Cell renderer invoked with `(CellCoord, CellPin)`.
    #[prop(optional, strip_option, into)]
    render_cell: Option<Callback<(CellCoord, CellPin), AnyView>>,
    /// Renders content that stays mounted while its slot goes from cell to cell, so that a scroll only changes what
    /// differs between two cells. Takes the place of `render_cell` and `render_placeholder`.
    #[prop(optional, strip_option, into)]
    render_recycled_cell: Option<Callback<RecycledCell, AnyView>>,
    /// Renders the placeholder of a cell for [`RowContent::Placeholder`].
    #[prop(optional, strip_option, into)]
    render_placeholder: Option<Callback<(CellCoord, CellPin), AnyView>>,
    /// Default height for unmeasured rows in logical pixels (default `36.0`).
    #[prop(default = 36.0f32)]
    default_row_height: f32,
    /// Default width for unmeasured columns in logical pixels (default `120.0`).
    #[prop(default = 120.0f32)]
    default_col_width: f32,
    /// Vertical spacing between rows in logical pixels.
    #[prop(default)]
    row_gap: f32,
    /// Horizontal spacing between columns in logical pixels.
    #[prop(default)]
    col_gap: f32,
    /// Top content padding in logical pixels.
    #[prop(default)]
    padding_top: f32,
    /// Bottom content padding in logical pixels.
    #[prop(default)]
    padding_bottom: f32,
    /// Left content padding in logical pixels.
    #[prop(default)]
    padding_left: f32,
    /// Right content padding in logical pixels.
    #[prop(default)]
    padding_right: f32,
    /// Number of frozen leading header rows (`0..frozen_rows`).
    #[prop(default)]
    frozen_rows: usize,
    /// Number of frozen leading columns (`0..frozen_cols`).
    #[prop(default)]
    frozen_cols: usize,
    /// Extra scrollable rows rendered before and after the visible band (default `2`).
    #[prop(default = 2usize)]
    overscan_rows: usize,
    /// Extra scrollable columns rendered before and after the visible band (default `2`).
    #[prop(default = 2usize)]
    overscan_cols: usize,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    #[prop(default)]
    direction: InlineDirection,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    /// Ignored when `controller` is set, which carries its own.
    #[prop(default)]
    row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows. Ignored when `controller` is set.
    #[prop(default)]
    scroll_edge: ScrollEdge,
    /// Auto-measure row heights from mounted cell `.on_resize` feedback (default `false`).
    #[prop(default)]
    auto_measure_rows: bool,
    /// First row index eligible for row auto-measurement when `auto_measure_rows` is `true`
    /// (default `0`, set to `Some(1)` to keep a fixed header row while data rows auto-measure).
    #[prop(optional, strip_option)]
    auto_measure_from_row: Option<usize>,
    /// Auto-measure column widths from mounted cell `.on_resize` feedback (default `false`).
    #[prop(default)]
    auto_measure_cols: bool,
    /// Enable built-in arrow/Home/End/PageUp/PageDown 2D keyboard navigation (default `true`).
    /// Set to `false` when a higher-level widget owns spreadsheet keyboard shortcuts.
    #[prop(default = true)]
    keyboard_navigation: bool,
    /// Optional explicit viewport width override in logical pixels.
    #[prop(default)]
    viewport_width_override: OptProp<f32>,
    /// Optional explicit viewport height override in logical pixels.
    #[prop(default)]
    viewport_height_override: OptProp<f32>,
    /// Optional controlled selected [`CellCoord`].
    #[prop(default)]
    selected_cell: OptProp<CellCoord>,
    /// Fired when a cell is selected via press or keyboard navigation.
    #[prop(optional, strip_option, into)]
    on_select_cell: Option<Callback<CellCoord>>,
    /// Fired when 2D keyboard navigation moves focus to `(next_cell, direction)`.
    #[prop(optional, strip_option, into)]
    on_navigate_cell: Option<Callback<(CellCoord, NavDirection)>>,
    /// Fired with clamped `(scroll_x, scroll_y)` whenever user/host scroll updates the grid.
    #[prop(optional, strip_option, into)]
    on_scroll: Option<Callback<(f64, f64)>>,
    /// Fired with `(width, height)` whenever viewport layout or override dimensions change.
    #[prop(optional, strip_option, into)]
    on_viewport_change: Option<Callback<(f32, f32)>>,
    /// Fired with `(row, measured_height_px)` when auto-measurement records a new row height.
    #[prop(optional, strip_option, into)]
    on_row_measured: Option<Callback<(usize, f32)>>,
    /// Optional WAI-ARIA configuration (`AriaConfig::grid(...)` for `grid`/`gridcell`). With grid cells, the grid
    /// also says how many rows and columns there are and which one a cell is in. In browsers, the cells of a row
    /// belong to a `row`, as long as the grid has a `test_id`: the row finds its cells by their ids.
    #[prop(default)]
    aria: AriaConfig,
    /// For a grid whose `render_recycled_cell` gives the cells their roles itself: gives it rows in browsers too, and
    /// says what a row is beyond its number, such as its level.
    #[prop(optional, strip_option, into)]
    row_semantics: Option<Callback<ReadSignal<Option<usize>>, AriaProps>>,
    /// Optional `test_id` applied to the scroll container and sub-elements.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional user [`TypedStyle`] merged onto the outer wrapper.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra [`ModifierList`] attached to the scroll container.
    #[prop(default)]
    with: ModifierList,
) -> impl nativeview_view::View {
    let row_count = row_count.into_copy();
    let col_count = col_count.into_copy();
    let vp_w_ov = viewport_width_override.into_copy();
    let vp_h_ov = viewport_height_override.into_copy();
    let selected_cell = selected_cell.into_copy();
    let nv_style = nv_style.into_copy();

    let base_id: Option<Arc<str>> = untrack(|| test_id.get().map(|s| Arc::from(s.as_ref())));

    let ctrl = match controller {
        Some(existing) => existing,
        None => {
            let init_rows = untrack(|| row_count.get()).unwrap_or(0);
            let init_cols = untrack(|| col_count.get()).unwrap_or(0);
            VirtualGrid2DController::new(Grid2DControllerConfig {
                row_count: init_rows,
                col_count: init_cols,
                default_row_height,
                default_col_width,
                row_gap,
                col_gap,
                padding_top,
                padding_bottom,
                padding_left,
                padding_right,
                frozen_rows,
                frozen_cols,
                overscan_rows,
                overscan_cols,
                direction,
                row_content,
                scroll_edge,
            })
        }
    };

    let signals = ctrl.signals();
    let eff_dir = ctrl.direction();

    untrack(|| {
        let rc = row_count.get();
        let cc = col_count.get();
        if rc.is_some() || cc.is_some() {
            let r = rc.unwrap_or_else(|| signals.row_count.get());
            let c = cc.unwrap_or_else(|| signals.col_count.get());
            ctrl.set_dimensions(r, c);
        }
        let w = pos_finite(vp_w_ov.get()).unwrap_or(0.0);
        let h = pos_finite(vp_h_ov.get()).unwrap_or(0.0);
        if (w > 0.0 || h > 0.0)
            && let Some(dim) = ctrl.on_viewport_layout(w, h)
            && let Some(cb) = on_viewport_change
        {
            let _ = cb.try_call(dim);
        }
    });

    create_effect(move || {
        let rc = row_count.get();
        let cc = col_count.get();
        if rc.is_some() || cc.is_some() {
            let r = rc.unwrap_or_else(|| untrack(|| signals.row_count.get()));
            let c = cc.unwrap_or_else(|| untrack(|| signals.col_count.get()));
            ctrl.set_dimensions(r, c);
        }
    });
    create_effect(move || {
        let w = pos_finite(vp_w_ov.get()).unwrap_or(0.0);
        let h = pos_finite(vp_h_ov.get()).unwrap_or(0.0);
        if (w > 0.0 || h > 0.0)
            && let Some(dim) = ctrl.on_viewport_layout(w, h)
            && let Some(cb) = on_viewport_change
        {
            let _ = cb.try_call(dim);
        }
    });

    let init_sel = untrack(|| selected_cell.get());
    let selection_enabled =
        init_sel.is_some() || on_select_cell.is_some() || on_navigate_cell.is_some();
    let local_selected = LocalSignal::new(init_sel);
    create_effect(move || {
        if let Some(sel) = selected_cell.get()
            && untrack(|| local_selected.get()) != Some(sel)
        {
            local_selected.set(Some(sel));
        }
    });
    let selected_read: Option<ReadSignal<Option<CellCoord>>> =
        selection_enabled.then(|| local_selected.read_only());

    let has_cells = aria.item_role == Some(AriaRole::GridCell);
    let has_rows =
        base_id.is_some() && PlatformKind::runtime().is_web() && (has_cells || row_semantics.is_some());

    let ctx = CellRenderContext {
        ctrl,
        render_cell,
        render_recycled_cell,
        render_placeholder,
        auto_measure_rows,
        auto_measure_from_row: auto_measure_from_row.unwrap_or(0),
        auto_measure_cols,
        measure: (auto_measure_rows || auto_measure_cols).then(LayoutMark::new),
        selected_read,
        local_selected,
        on_select_cell,
        on_row_measured,
        has_rows,
    };

    let body_cells = build_cell_band(
        CellBand::Body,
        ctx,
        &aria,
        base_id.clone(),
    );
    let body_cells = if let Some(placed) = signals.placed {
        let (cols, rows) = (signals.frozen_cols_extent, signals.frozen_rows_extent);
        let axis = |axis, placed, viewport, covers, beside| HoldAxis {
            axis,
            direction: eff_dir,
            placed,
            viewport,
            frozen: Some(FrozenBand { covers, beside }),
        };
        let x = axis(Axis::Horizontal, placed[0], signals.viewport_width, cols, rows);
        let y = axis(Axis::Vertical, placed[1], signals.viewport_height, rows, cols);
        hold(body_cells, &[x, y])
    } else {
        body_cells
    };
    let mut canvas = Node::new();
    if let Some(ref id) = base_id {
        canvas = canvas.test_id(format!("{id}-canvas"));
    }
    canvas = canvas
        .style(move || {
            TypedStyle::new()
                .position(Position::Relative)
                .flex_shrink(0.0)
                .width_px(signals.total_width.get() as f32)
                .height_px(signals.total_height.get() as f32)
        })
        .child(body_cells);

    let scrolled = on_scroll_settled(move || {
        // A finger resting on the content has not let go.
        if ctrl.user_scroll_state() != UserScrollState::Dragging {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        }
    });

    let mut scroll_node = Node::new();
    if let Some(ref id) = base_id {
        scroll_node = scroll_node.debug_id(id.to_string()).test_id(id.to_string());
    }
    if let Some(container_aria) = build_container_aria(&aria, Axis::Vertical) {
        scroll_node = scroll_node.aria(container_aria);
    }
    if has_cells {
        scroll_node = scroll_node.with(table_effect(
            move || (signals.row_count.get(), signals.col_count.get()),
            |tx, node, (rows, columns): &(usize, usize)| {
                tx.edit::<TableSemantics>(node).row_count(*rows as u32).col_count(*columns as u32);
            },
        ));
    }
    if selection_enabled && keyboard_navigation {
        scroll_node = scroll_node.with(table_effect(
            || Some(0i16),
            |tx, node, &tab| {
                tx.edit::<Interaction>(node).tab_index(tab);
            },
        ));
    }

    scroll_node = scroll_node
        .with(
            ScrollProps::new()
                .axes(ScrollAxes::Both)
                .overflow_anchor(OverflowAnchor::None)
                .restore_scroll(false),
        )
        .with(table_effect(
            move || {
                (
                    signals.total_width.get() as f32,
                    signals.total_height.get() as f32,
                )
            },
            |tx, node, &(tw, th)| {
                tx.edit::<Scroll>(node)
                    .virtual_total_width(Some(tw))
                    .virtual_total_height(Some(th));
            },
        ))
        .with(table_effect(
            move || signals.scroll_cmd.get(),
            |tx, node, &cmd: &ScrollCommand| {
                if cmd.seq != 0 {
                    tx.edit::<Scroll>(node)
                        .requested_scroll_x(cmd.req_x)
                        .requested_scroll_y(cmd.req_y)
                        .requested_scroll_seq(cmd.seq);
                }
            },
        ))
        .with(with)
        .style(move || {
            let mut s = TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_anchor(OverflowAnchor::None);
            if eff_dir == InlineDirection::Rtl {
                s = s.direction(LayoutDirection::Rtl);
            }
            s
        })
        .with(on_dispatch_batch_end(
            move |id| ctrl.set_post_dispatch_hook(id),
            move || ctrl.flush_pending_measurements(),
        ))
        .on_resize(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let w = pos_finite(untrack(|| vp_w_ov.get())).unwrap_or(ev.width());
            let h = pos_finite(untrack(|| vp_h_ov.get())).unwrap_or(ev.height());
            if let Some(dim) = ctrl.on_viewport_layout_at(w, h, now_ms)
                && let Some(cb) = on_viewport_change
            {
                let _ = cb.try_call(dim);
            }
        })
        .on_scroll(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let x = match eff_dir {
                InlineDirection::Ltr => f64::from(ev.x()),
                InlineDirection::Rtl => -f64::from(ev.x()),
            };
            if let Some(offset) = ctrl.on_host_scroll(x, f64::from(ev.y()), now_ms)
                && let Some(cb) = on_scroll
            {
                let _ = cb.try_call(offset);
            }
            scrolled();
        })
        .on_scroll_snap(move |cx| {
            let now_ms = cx.event().timestamp().0 / 1_000;
            ctrl.set_user_scroll_state(UserScrollState::Idle);
            ctrl.tick(now_ms);
        })
        .on_scroll_prepare(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            ctrl.on_prepare_rect(ev.x(), ev.y(), ev.width(), ev.height(), now_ms);
        })
        .on_pointer(InteractionEvent::PointerDown, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Dragging);
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        });
    if keyboard_navigation {
        scroll_node = scroll_node.on_key(InteractionEvent::KeyDown, move |cx| {
            let Some(nav_dir) = key_to_nav_direction(cx.event().key()) else {
                return;
            };
            let cur = untrack(|| local_selected.get()).unwrap_or(CellCoord::new(0, 0));
            if let Some(next_cell) = ctrl.navigate(cur, nav_dir) {
                local_selected.set(Some(next_cell));
                ctrl.scroll_to_cell(
                    next_cell.row,
                    next_cell.col,
                    ScrollAlign::Nearest,
                    ScrollAlign::Nearest,
                );
                if let Some(cb) = on_navigate_cell {
                    let _ = cb.try_call((next_cell, nav_dir));
                }
                if let Some(cb) = on_select_cell {
                    let _ = cb.try_call(next_cell);
                }
            }
        });
    }
    let rows = base_id.clone().filter(|_| has_rows).map(|base| rows::rows(ctrl, base, row_semantics));
    scroll_node = scroll_node.child((canvas, rows, ctx.measure.map(LayoutMark::node)));

    let frozen_overlays = build_frozen_overlays(ctx, &aria, base_id.clone());

    let mut wrapper = Node::new();
    if let Some(ref id) = base_id {
        wrapper = wrapper.test_id(format!("{id}-wrapper"));
    }
    wrapper
        .style(move || {
            let mut base = TypedStyle::new()
                .position(Position::Relative)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .overflow(Overflow::Clip);
            base = match pos_finite(vp_w_ov.get()) {
                Some(w) => base.width_px(w),
                None => base.width_pct(100.0),
            };
            base = match pos_finite(vp_h_ov.get()) {
                Some(h) => base.height_px(h),
                None => base.height_pct(100.0),
            };
            nv_style.with(|extra| base.merge_opt(extra.as_ref()))
        })
        .child((scroll_node, frozen_overlays))
        .into_any_view()
}
