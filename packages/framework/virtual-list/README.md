<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-virtual-list`

[![crates.io](https://img.shields.io/crates/v/nativeview-virtual-list.svg)](https://crates.io/crates/nativeview-virtual-list)
[![docs.rs](https://docs.rs/nativeview-virtual-list/badge.svg)](https://docs.rs/nativeview-virtual-list)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-virtual-list) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/virtual-list)

Pure sans-IO virtualization engine and optional headless reactive view components for Native View Engine.

All core modules are `wasm32`-clean, deterministic, and designed for zero heap allocations on
steady-state scroll, measurement, anchoring, recycling, and sticky-header paths.

## Capabilities

- **Sub-pixel fixed-point geometry (`px`)**: [`Px16`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=Px16) and [`Px16Sum`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=Px16Sum) represent lengths in 1/16
  logical pixels (0.0625 px resolution) without cumulative floating-point drift.
- **Dual-accumulator Fenwick sizing (`fenwick`, `estimator`, `size_model`)**: `O(log N)` prefix
  sums, lower-bound lookups, and 0-allocation measurement updates; updating the default running
  estimate updates all unmeasured rows in `O(1)`.
- **Pluggable layouts (`layout`, `sliver`)**: [`VirtualLayout`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=VirtualLayout) trait with [`LinearLayout`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=LinearLayout),
  multi-column [`GridLayout`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=GridLayout), waterfall [`MasonryLayout`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=MasonryLayout), dual-axis [`Grid2DLayout`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=Grid2DLayout), and
  composable [`SliverCoordinator`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=SliverCoordinator) supporting vertical/horizontal axes, LTR/RTL inline
  direction, gaps, padding, and `FlowSpacers` or `PositionedCanvas` placement.
- **Gesture-aware scroll anchoring (`anchor`)**: [`AnchorEngine`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=AnchorEngine) with MVCP states (`Idle`,
  `Dragging`, `Flinging`, `Scrubbing`), bounce guards, Web multi-frame anchor lock, un-inverted
  chat `StickToEnd`, and multi-step `scroll_to_index` convergence.
- **Scroll helpers, recycling, and sticky headers (`scroll_helpers`, `recycle`, `sticky`)**:
  velocity-adaptive overscan and lazy prefetch ranges, 10M+ row page-compressed coordinate
  mapping ([`CoordMapper`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=CoordMapper)), edge latches ([`EdgeLatch`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=EdgeLatch)), viewability dwell tracking
  ([`ViewabilityTracker`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=ViewabilityTracker)), typed slot recycling ([`RenderStack`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=RenderStack)), and push/stack sticky
  headers ([`StickyHeaderEngine`](https://docs.rs/nativeview-virtual-list/latest/nativeview_virtual_list/?search=StickyHeaderEngine)).
- **Headless reactive views (`view`, default feature)**: unstyled `nativeview-view` components
  (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`) with
  `.on_resize` auto-measurement, reused row slots, and ARIA set semantics.

## Fast scrolling

Every virtualized view reuses the slots of rows that scrolled away. Two options decide what a slot
shows when a scroll brings in more rows than one frame has time for.

`RowContent` sets what a slot shows while its row waits:

- `RowContent::Exact` mounts every row in the frame that scrolls to it. No slot shows another row,
  and a frame takes as long as its rows need. This is the default outside the web.
- `RowContent::Stale` keeps the row the slot showed before until the new one fits into a frame.
  Rows on screen come first, and rows that already left are not mounted. A scroll that fits its
  frame shows no old row. This is the default on the web.
- `RowContent::Placeholder` works like `Stale`, but a waiting slot shows the view from
  `render_placeholder`, which receives the row's index. Without `render_placeholder`, and with
  `render_recycled_item`, it behaves like `Stale`.

`ScrollEdge` sets what the browser shows when it scrolls past the last rendered row before the next
frame is ready:

- `ScrollEdge::Free` scrolls the rows with the page and leaves the space behind them empty. This is
  the default.
- `ScrollEdge::Hold` keeps the last rendered rows in the viewport until the next frame. The scroll
  position, the scrollbar, and momentum are not affected. In a grid with frozen rows or columns,
  the cells move together with the frozen ones in the app's frames. `Hold` has an effect on the web
  only; other platforms scroll and render in the same frame.

```rust
use nativeview_virtual_list::{RowContent, ScrollEdge, VirtualListControllerConfig};

let config = VirtualListControllerConfig {
    item_count: 10_000,
    fixed_item_size: Some(44.0),
    row_content: RowContent::Placeholder,
    scroll_edge: ScrollEdge::Hold,
    ..VirtualListControllerConfig::default()
};
assert_eq!(config.row_content, RowContent::Placeholder);
```

## Example

```rust
use nativeview_virtual_list::{
    Axis, IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig,
    PlacedItem, Px16, Px16Sum, SizeModel, ViewportGeometry, VirtualLayout,
};

let mut sizes = SizeModel::new(10_000, Px16::from_f32_item(48.0));
sizes.record_measurement(
    0,
    ItemKey::from_u64(0),
    ItemType::DEFAULT,
    Px16::from_f32_item(72.0),
    ItemLoadState::Ready,
);

let layout = LinearLayout::new(LinearLayoutConfig {
    axis: Axis::Vertical,
    gap_px16: Px16::from_f32(8.0),
    ..LinearLayoutConfig::default()
});
let catalog = IndexCatalog::new(10_000);
let viewport = ViewportGeometry::new(
    Px16Sum::from_f32(400.0),
    Px16::from_f32(600.0),
    Px16::from_f32(360.0),
    Px16::from_f32(120.0),
    Px16::from_f32(120.0),
);

let mut visible: Vec<PlacedItem> = Vec::with_capacity(32);
let window = layout.compute_visible(&sizes, &catalog, &viewport, &mut visible);
assert!(window.is_conserved());
assert!(!visible.is_empty());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
