//! `ScrollEdge::Hold`: wherever the browser scrolls before the next frame, the viewport shows
//! placed rows, and rows that are in view stay where they are.

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use nativeview_style::{PlatformKind, scoped_runtime_platform_kind};
use nativeview_tables::tables::{Layout, Overflow, Position, Transform, Visual};
use nativeview_view::{IntoAnyView, Text};
use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, Grid2DControllerConfig, InlineDirection, ItemKey, PositioningMode,
    RowContent, ScrollEdge, Sliver, SliverScrollView, VirtualGrid2D, VirtualGrid2DController,
    VirtualList, VirtualListController, VirtualListControllerConfig,
};
use crate::support::{Host, NO_OVERSCAN};

/// One sticky layer as the browser sees it along its axis.
#[derive(Clone, Copy, Debug)]
struct Layer {
    /// Where it lies in the canvas while it does not stick.
    at: f32,
    size: f32,
    /// Its insets from the start and the end of the viewport.
    insets: Option<(f32, f32)>,
}

impl Layer {
    fn read(store: &NodeStore, layer: NodeId, spacer: NodeId, axis: Axis, canvas: Option<f32>) -> Self {
        let l = store.try_row::<Layout>(layer).expect("layer layout");
        assert_eq!(l.position(), Position::Sticky);
        let s = store.try_row::<Layout>(spacer).expect("spacer layout");
        let (size, before) = match axis {
            Axis::Vertical => (l.height().value(), s.height().value()),
            Axis::Horizontal => (l.width().value(), s.width().value()),
        };
        let (start, end) = match axis {
            Axis::Vertical => (l.inset_top(), l.inset_bottom()),
            Axis::Horizontal => (l.inset_left(), l.inset_right()),
        };
        // A right-to-left canvas lays the spacer out from the right.
        let at = canvas.map_or(before, |total| total - before - size);
        let insets = (!start.is_auto()).then(|| (start.value(), end.value()));
        Self { at, size, insets }
    }

    /// Where CSS puts the layer in the canvas at `scroll`.
    fn stuck(self, scroll: f32, viewport: f32, total: f32) -> f32 {
        let Some((start, end)) = self.insets else { return self.at };
        let lowest = scroll + viewport - end - self.size;
        let highest = scroll + start;
        self.at.min(lowest).max(highest).clamp(0.0, total - self.size)
    }

    /// At every scroll position the part of the viewport after `frozen` is covered, and a layer
    /// that covers it by itself does not move.
    fn assert_holds(self, viewport: f32, total: f32, frozen: f32) {
        assert!(self.size >= viewport - frozen, "{self:?} covers no viewport");
        let max = total - viewport;
        for step in 0..=400 {
            let scroll = max * step as f32 / 400.0;
            let at = self.stuck(scroll, viewport, total);
            assert!(
                at <= scroll + frozen + 0.1 && at + self.size >= scroll + viewport - 0.1,
                "gap at {scroll}: layer {at}..{} of {self:?}",
                at + self.size,
            );
            if self.at <= scroll + frozen && self.at + self.size >= scroll + viewport {
                assert!((at - self.at).abs() < 0.1, "rows in view moved at {scroll}: {self:?}");
            }
        }
    }

    /// Where the app scrolled to, every row is where it belongs.
    fn assert_rests(self, scroll: f32, viewport: f32, total: f32) {
        let at = self.stuck(scroll, viewport, total);
        assert!((at - self.at).abs() < 0.1, "{self:?} moved to {at} at rest, scrolled to {scroll}");
    }
}

/// `(spacer, layer)` inside `canvas`.
fn layer_in(store: &NodeStore, canvas: NodeId) -> (NodeId, NodeId) {
    let flow = store.children(canvas)[0];
    let nodes = store.children(flow);
    assert_eq!(nodes.len(), 2);
    (nodes[0], nodes[1])
}

fn shift(store: &NodeStore, node: NodeId) -> (f32, f32) {
    let t = store.try_row::<Transform>(node).expect("transform");
    (t.translate_x(), t.translate_y())
}

fn config(edge: ScrollEdge) -> VirtualListControllerConfig {
    VirtualListControllerConfig {
        item_count: 10_000,
        fixed_item_size: Some(40.0),
        positioning: PositioningMode::PositionedCanvas,
        row_content: RowContent::Exact,
        scroll_edge: edge,
        overscan: NO_OVERSCAN,
        ..VirtualListControllerConfig::default()
    }
}

fn list(config: impl FnOnce() -> VirtualListControllerConfig + 'static) -> Host {
    Host::new(move || {
        VirtualList::builder()
            .controller(VirtualListController::new(config()))
            .viewport_override(400.0)
            .test_id("list")
            .render_item(|i: usize| Text(format!("row {i}")).into_any_view())
            .build()
    })
}

#[test]
fn a_list_covers_the_viewport_wherever_the_browser_scrolls() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = list(|| config(ScrollEdge::Hold));
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    for y in [0.0, 4_010.0, 90_000.0, 399_600.0, 30.0] {
        host.scroll(scroller, 0.0, y);
        let store = host.surface.store();
        let (spacer, layer) = layer_in(store, canvas);
        let read = Layer::read(store, layer, spacer, Axis::Vertical, None);
        read.assert_holds(400.0, 400_000.0, 0.0);
        let inner = store.children(layer)[0];
        assert_eq!(shift(store, inner), (0.0, -read.at), "rows keep their canvas position");
        let mut tops: Vec<f32> = host.slots(inner).into_iter().map(|s| s.0).collect();
        tops.sort_by(f32::total_cmp);
        assert!((tops[0] - read.at).abs() <= 40.0 && tops[0] >= read.at);
        assert_eq!(tops[tops.len() - 1] + 40.0, read.at + read.size);
        read.assert_rests(y, 400.0, 400_000.0);
    }
}

#[test]
fn a_flow_list_holds_its_items_box() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = list(|| VirtualListControllerConfig {
        positioning: PositioningMode::FlowSpacers,
        ..config(ScrollEdge::Hold)
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    for y in [0.0, 8_000.0, 399_600.0] {
        host.scroll(scroller, 0.0, y);
        let store = host.surface.store();
        let items = store.try_row::<Layout>(host.find("list-items")).expect("items box");
        let (spacer, node) = layer_in(store, canvas);
        let layer = Layer::read(store, node, spacer, Axis::Vertical, None);
        assert_eq!(items.position(), Position::Absolute);
        assert_eq!(items.inset_top().value(), layer.at);
        assert_eq!(store.children(host.find("list-items")).len() as f32 * 40.0, layer.size);
        layer.assert_holds(400.0, 400_000.0, 0.0);
    }
}

#[test]
fn a_right_to_left_list_holds_from_the_other_side() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = list(|| VirtualListControllerConfig {
        axis: Axis::Horizontal,
        direction: InlineDirection::Rtl,
        ..config(ScrollEdge::Hold)
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    for x in [0.0, 12_000.0, 399_600.0] {
        host.scroll(scroller, -x, 0.0);
        let store = host.surface.store();
        let (spacer, layer) = layer_in(store, canvas);
        let read = Layer::read(store, layer, spacer, Axis::Horizontal, Some(400_000.0));
        read.assert_holds(400.0, 400_000.0, 0.0);
        assert_eq!(shift(store, store.children(layer)[0]).0, -read.at);
        read.assert_rests(400_000.0 - 400.0 - x, 400.0, 400_000.0);
    }
}

/// The rows and columns of a grid, as layers.
fn grid(frozen_rows: usize, frozen_cols: usize, padding: f32) -> (Host, impl Fn(&Host) -> [Layer; 2]) {
    let host = Host::new(move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 1_000,
            col_count: 200,
            default_row_height: 40.0,
            default_col_width: 100.0,
            frozen_rows,
            frozen_cols,
            padding_top: padding,
            padding_bottom: padding,
            padding_left: padding,
            padding_right: padding,
            overscan_rows: 1,
            overscan_cols: 1,
            row_content: RowContent::Exact,
            scroll_edge: ScrollEdge::Hold,
            ..Grid2DControllerConfig::default()
        });
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(400.0)
            .test_id("grid")
            .render_cell(|(c, _): (CellCoord, CellPin)| Text(format!("{}:{}", c.row, c.col)).into_any_view())
            .build()
    });
    let layers = |host: &Host| {
        let store = host.surface.store();
        let (spacer, layer) = layer_in(store, host.find("grid-canvas"));
        let rows = Layer::read(store, layer, spacer, Axis::Vertical, None);
        let (spacer, layer) = layer_in(store, layer);
        let cols = Layer::read(store, layer, spacer, Axis::Horizontal, None);
        assert_eq!(shift(store, store.children(layer)[0]), (-cols.at, -rows.at));
        [rows, cols]
    };
    (host, layers)
}

const GRID_SCROLLS: [(f32, f32); 5] =
    [(0.0, 0.0), (5_030.0, 0.0), (5_030.0, 20_010.0), (19_600.0, 39_600.0), (10.0, 10.0)];

#[test]
fn a_grid_holds_both_axes() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let (mut host, layers) = grid(0, 0, 0.0);
    let scroller = host.find("grid");
    for (x, y) in GRID_SCROLLS {
        host.scroll(scroller, x, y);
        let [rows, cols] = layers(&host);
        rows.assert_holds(400.0, 40_000.0, 0.0);
        cols.assert_holds(400.0, 20_000.0, 0.0);
        rows.assert_rests(y, 400.0, 40_000.0);
        cols.assert_rests(x, 400.0, 20_000.0);
    }
}

#[test]
fn under_a_frozen_header_rows_hold_below_it_and_columns_move_with_it() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let (mut host, layers) = grid(1, 0, 0.0);
    let scroller = host.find("grid");
    for (x, y) in GRID_SCROLLS {
        host.scroll(scroller, x, y);
        let [rows, cols] = layers(&host);
        rows.assert_holds(400.0, 40_000.0, 40.0);
        rows.assert_rests(y, 400.0, 40_000.0);
        assert_locked(cols, x, 20_000.0);
    }
}

#[test]
fn beside_frozen_bands_cells_move_only_with_the_app() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let (mut host, layers) = grid(1, 1, 0.0);
    let scroller = host.find("grid");
    for (x, y) in GRID_SCROLLS {
        host.scroll(scroller, x, y);
        let [rows, cols] = layers(&host);
        assert_locked(rows, y, 40_000.0);
        assert_locked(cols, x, 20_000.0);
    }
}

/// The layer stays where it is on the screen, as far as the canvas goes.
fn assert_locked(layer: Layer, scroll: f32, total: f32) {
    layer.assert_rests(scroll, 400.0, total);
    let on_screen = layer.at - scroll;
    for ahead in [-900.0, -30.0, 30.0, 900.0] {
        let ahead = (scroll + ahead).clamp(0.0, total - 400.0);
        let shown = layer.stuck(ahead, 400.0, total) - ahead;
        let room = total - layer.size - ahead;
        assert!((shown - on_screen.max(-ahead).min(room)).abs() < 0.1, "{layer:?} left its band at {ahead}");
    }
}

#[test]
fn padding_and_gaps_at_the_edge_of_the_viewport_stay_in_view() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    for (rows, cols) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (mut host, layers) = grid(rows, cols, 80.0);
        let scroller = host.find("grid");
        let (width, height) = (20_160.0, 40_160.0);
        for (x, y) in [(0.0, 0.0), (30.0, 30.0), (width - 400.0, height - 400.0), (500.0, 500.0)] {
            host.scroll(scroller, x, y);
            let [r, c] = layers(&host);
            r.assert_rests(y, 400.0, height);
            c.assert_rests(x, 400.0, width);
        }
    }
    for positioning in [PositioningMode::FlowSpacers, PositioningMode::PositionedCanvas] {
        let mut host = list(move || VirtualListControllerConfig { gap: 300.0, positioning, ..config(ScrollEdge::Hold) });
        let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
        let total = 10_000.0 * 340.0 - 300.0;
        for y in [0.0, 50.0, 170.0, 339.0, 34_100.0, total - 400.0] {
            host.scroll(scroller, 0.0, y);
            let store = host.surface.store();
            let (spacer, layer) = layer_in(store, canvas);
            Layer::read(store, layer, spacer, Axis::Vertical, None).assert_rests(y, 400.0, total);
        }
    }
}

#[test]
fn a_list_of_unmeasured_rows_that_fits_is_not_clipped() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let host = list(|| VirtualListControllerConfig { item_count: 3, fixed_item_size: None, ..config(ScrollEdge::Hold) });
    let store = host.surface.store();
    let (_, layer) = layer_in(store, host.find("list-canvas"));
    let overflow = store.try_row::<Visual>(layer).map(|v| v.overflow_y()).unwrap_or(Overflow::Visible);
    assert_eq!(overflow, Overflow::Visible, "rows may turn out taller than their estimate");
}

#[test]
fn slivers_hold_boxes_and_items_as_one() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = Host::new(|| {
        SliverScrollView::builder()
            .slivers(vec![
                Sliver::box_view(ItemKey(1), 100.0, || Text("box").into_any_view()),
                Sliver::list(ItemKey(2), 1_000)
                    .fixed_item_size(40.0)
                    .render_item(|i: usize| Text(format!("row {i}")).into_any_view()),
            ])
            .viewport_override(400.0)
            .scroll_edge(ScrollEdge::Hold)
            .test_id("slivers")
            .build()
    });
    let (scroller, canvas) = (host.find("slivers"), host.find("slivers-canvas"));
    for y in [0.0, 60.0, 9_000.0, 39_700.0] {
        host.scroll(scroller, 0.0, y);
        let store = host.surface.store();
        let (spacer, layer) = layer_in(store, canvas);
        let read = Layer::read(store, layer, spacer, Axis::Vertical, None);
        read.assert_holds(400.0, 40_100.0, 0.0);
        read.assert_rests(y, 400.0, 40_100.0);
    }
}

#[test]
fn a_list_shorter_than_the_viewport_does_not_stick() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    for count in [0, 3] {
        let host = list(move || VirtualListControllerConfig { item_count: count, ..config(ScrollEdge::Hold) });
        let store = host.surface.store();
        let (spacer, layer) = layer_in(store, host.find("list-canvas"));
        let read = Layer::read(store, layer, spacer, Axis::Vertical, None);
        assert_eq!((read.at, read.size), (0.0, count as f32 * 40.0));
        assert!(read.insets.is_none(), "{read:?}");
    }
}

#[test]
fn only_the_web_and_only_hold_add_a_layer() {
    for (platform, edge) in [(PlatformKind::Web, ScrollEdge::Free), (PlatformKind::Ios, ScrollEdge::Hold)] {
        let _platform = scoped_runtime_platform_kind(platform);
        let host = list(move || config(edge));
        let canvas = host.find("list-canvas");
        assert_eq!(host.slots(canvas).len(), 10, "rows are children of the canvas");
    }
}

#[test]
fn a_right_to_left_grid_holds_from_the_other_side() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    for frozen_cols in [0usize, 1] {
        let mut host = Host::new(move || {
            let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
                row_count: 1_000,
                col_count: 200,
                default_row_height: 40.0,
                default_col_width: 100.0,
                frozen_cols,
                overscan_rows: 1,
                overscan_cols: 1,
                direction: InlineDirection::Rtl,
                row_content: RowContent::Exact,
                scroll_edge: ScrollEdge::Hold,
                ..Grid2DControllerConfig::default()
            });
            VirtualGrid2D::builder()
                .controller(ctrl)
                .viewport_width_override(400.0)
                .viewport_height_override(400.0)
                .test_id("rtl-grid-hold")
                .render_cell(|(c, _): (CellCoord, CellPin)| {
                    Text(format!("{}:{}", c.row, c.col)).into_any_view()
                })
                .build()
        });
        let scroller = host.find("rtl-grid-hold");
        let canvas = host.find("rtl-grid-hold-canvas");
        for (x, y) in GRID_SCROLLS {
            host.scroll(scroller, -x, y);
            let store = host.surface.store();
            let (r_spacer, r_layer) = layer_in(store, canvas);
            let rows = Layer::read(store, r_layer, r_spacer, Axis::Vertical, None);
            let (c_spacer, c_layer) = layer_in(store, r_layer);
            let cols = Layer::read(store, c_layer, c_spacer, Axis::Horizontal, Some(20_000.0));
            assert_eq!(shift(store, store.children(c_layer)[0]), (-cols.at, -rows.at));
            let view_x = 20_000.0 - 400.0 - x;
            cols.assert_rests(view_x, 400.0, 20_000.0);
            if frozen_cols == 0 {
                rows.assert_holds(400.0, 40_000.0, 0.0);
                cols.assert_holds(400.0, 20_000.0, 0.0);
            } else {
                assert_locked(rows, y, 40_000.0);
                // RTL frozen column covers the right 100px of the 400px viewport:
                // inset_left = viewport - last - size, inset_right = viewport - size.
                let last = 100.0_f32.max((view_x + 400.0) - (cols.at + cols.size));
                let expected = Some((400.0 - last - cols.size, 400.0 - cols.size));
                assert_eq!(cols.insets, expected, "exact RTL frozen-col sticky insets: {cols:?}");
                assert!(cols.size >= 300.0, "RTL frozen-col hold layer must cover non-frozen viewport: {cols:?}");
            }
        }
    }
}
