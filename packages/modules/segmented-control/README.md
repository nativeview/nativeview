<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-segmented-control`

[![crates.io](https://img.shields.io/crates/v/nativeview-segmented-control.svg)](https://crates.io/crates/nativeview-segmented-control)
[![docs.rs](https://docs.rs/nativeview-segmented-control/badge.svg)](https://docs.rs/nativeview-segmented-control)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/segmented-control) · [API Reference](https://docs.rs/nativeview-segmented-control) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/segmented-control)

Native segmented control primitive (`nv.segmented_control`), flat [`SegmentedOptions`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=SegmentedOptions)
resource, and [`SegmentedControlEvent`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=SegmentedControlEvent) ABI for [Native View Engine](https://docs.rs/nativeview).

`nativeview-segmented-control` defines the [`SegmentedControl`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=SegmentedControl) node table, the zero-allocation
[`SegmentedOptions`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=SegmentedOptions) resource (`nv.res.segmented_options`), [`SegmentedControlEvent::Change`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=SegmentedControlEvent%3A%3AChange),
RTL-aware keyboard and pointer navigation helpers ([`resolve_segment_nav_key`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=resolve_segment_nav_key),
[`segment_index_from_norm`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=segment_index_from_norm)), shared light/dark geometry and color defaults
([`policy::SEGMENTED_CONTROL_POLICY`](https://docs.rs/nativeview-segmented-control/latest/nativeview_segmented_control/?search=policy%3A%3ASEGMENTED_CONTROL_POLICY)), and an opt-in layout measure hook
(`SegmentedControlMeasureHook` behind `feature = "layout"`).

Full usage recipes, platform notes, and troubleshooting live in
`packages/modules/segmented-control/docs/index.mdx`.

## Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedControlEventBufExt,
    SegmentedControlValue, SegmentedOptions, read_segmented_options,
    segmented_control_event_index,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let options = SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week"),
        SegmentOptionItem::new("month", "Month"),
    ]);
    SegmentedControlValue {
        sizing_labels: options.sizing_labels(),
        options: Some(options),
        selected_index: SegmentIndex(1),
        disabled: false,
        label: "Calendar view".to_owned(),
        tint: None,
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<SegmentedControl>(node).expect("segmented control row");
    let opts = read_segmented_options(&store, row.options()).expect("options resource");
    assert_eq!(opts.get(row.selected_index().as_usize().unwrap()).unwrap().label, "Week");

    let mut batch = EventBatchBuf::new();
    batch.push_segmented_control_change(SurfaceId::ROOT, node, TimestampUs(1), Some(2));
    let validated = batch.as_validated();
    assert_eq!(segmented_control_event_index(&validated.get(0).unwrap()), Some(Some(2)));
}
```

## Platform Adapters

Platform rendering and input adapters live in sibling leaf packages under
`packages/modules/segmented-control/`: Web DOM/SSR (`web/`), Skia (`skia/`), Apple AppKit/UIKit
(`apple/`), SwiftUI (`swiftui/`), Android Views (`android/`), Jetpack Compose (`compose/`),
Windows Win32/Direct2D (`windows/`), GTK4 (`gtk/`), Qt Widgets/Quick (`qt/`), and Flutter/Dart
(`flutter/`, `dart/`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
