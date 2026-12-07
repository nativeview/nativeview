# `nativeview-slider`

Pure-spec capability module defining the `nv.slider` node table (`Slider`), `SliderEvent` (`Change`, `Commit`), zero-allocation `f32` payload encoding (`encode_slider_value` / `decode_slider_value`), quantization and fraction helpers (`quantize_slider_value`, `slider_fraction`), cross-host `SLIDER_POLICY`, and opt-in zero-allocation `SliderMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_slider::{Slider, SliderEvent, SliderEventBufExt, SliderValue, slider_fraction};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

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
    tint: None,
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
assert!(!events.is_empty());
```
