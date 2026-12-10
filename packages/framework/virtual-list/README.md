# nativeview-virtual-list

Pure sans-IO virtualization engine for lists of arbitrary size, shared across native and `wasm32` hosts.

## Capabilities

- **Sub-pixel fixed-point geometry (`px`)**: `Px16(u32)` and `Px16Sum(u64)` represent lengths in 1/16 logical pixels (0.0625 px resolution) without cumulative float drift.
- **Dual-accumulator Fenwick sizing (`fenwick`, `estimator`, `size_model`)**: O(log N) prefix sums, lower-bound lookups, and 0-allocation measurement updates; updating the default running estimate updates all unmeasured rows in O(1).
- **Pluggable layouts (`layout`)**: `VirtualLayout` trait with `LinearLayout` supporting vertical/horizontal axes, LTR/RTL direction, gaps, padding, and `FlowSpacers` or `PositionedCanvas` placement.
- **UX-first scroll anchoring (`anchor`)**: gesture-aware MVCP (`Idle`, `Dragging`, `Flinging`, `Scrubbing`), bounce guards, Web multi-frame anchor lock, un-inverted chat `StickToEnd`, and multi-step `scroll_to_index` convergence.
- **Scroll helpers, recycling, and sticky headers (`scroll_helpers`, `recycle`, `sticky`)**: velocity-adaptive overscan and lazy prefetch ranges, 10M+ row page-compressed coordinate mapping, edge latches, viewability dwell tracking, opt-in/out typed slot recycling, and push/stack sticky headers.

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
assert_eq!(
    window.leading_spacer_px16.raw()
        + window.rendered_extent_px16.raw()
        + window.trailing_spacer_px16.raw(),
    window.total_extent_px16.raw()
);
assert!(!visible.is_empty());
```
