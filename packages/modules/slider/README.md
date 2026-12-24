<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-slider`

[![crates.io](https://img.shields.io/crates/v/nativeview-slider.svg)](https://crates.io/crates/nativeview-slider)
[![docs.rs](https://docs.rs/nativeview-slider/badge.svg)](https://docs.rs/nativeview-slider)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/slider) · [API Reference](https://docs.rs/nativeview-slider) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/slider)

Semantic native slider schema (`nv.slider`), [`SliderEvent`](https://docs.rs/nativeview-slider/latest/nativeview_slider/?search=SliderEvent) ABI, range math, cross-host
policy, and opt-in layout measurement for [Native View Engine](https://docs.rs/nativeview).

`nativeview-slider` is a pure-spec capability module with zero backend or UI-kit dependencies.
Use it directly when building custom runtimes, host plugins, or headless tests, or use
`NativeSlider` in `nativeview-ui` for `view!` apps.

# Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_slider::{
    Slider, SliderEvent, SliderEventBufExt, SliderValue, slider_event_value, slider_fraction,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    SliderValue {
        value: 50.0,
        min: 0.0,
        max: 100.0,
        step: 5.0,
        disabled: false,
        vertical: false,
        label: "Volume".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
        ..Default::default()
    }
    .write(&mut tx, node);
    tx.edit::<Slider>(node)
        .listen(SliderEvent::Change)
        .listen(SliderEvent::Commit);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Slider>(node).expect("slider row");
    assert!((slider_fraction(row.value(), row.min(), row.max()) - 0.5).abs() < 1e-6);

    let mut events = EventBatchBuf::new();
    events.push_slider_change(SurfaceId::ROOT, node, TimestampUs(100), 65.0);
    let ev = events.as_validated();
    assert_eq!(slider_event_value(&ev.get(0).expect("event")), Some((SliderEvent::Change, 65.0)));
}
```

# Platforms

Platform leaves live alongside this crate for Web (`<input type="range">`), Skia (paint-only),
macOS (`NSSlider`), iOS (`UISlider`), SwiftUI (`Slider`), Android (`SeekBar` and Jetpack
Compose `Slider`), Windows (Win32 `TRACKBAR_CLASSW` + Direct2D fallback), Linux (`GtkScale`),
Qt (`QSlider` + Qt Quick paint-only), and Flutter (`Slider.adaptive`). Enable `feature = "layout"`
for zero-allocation intrinsic sizing via `SliderMeasureHook`.

For full guides, platform details, recipes, and troubleshooting, see the
[Slider module documentation](https://nativeview.org/docs/modules/slider).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
