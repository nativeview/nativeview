<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gestures`

[![crates.io](https://img.shields.io/crates/v/nativeview-gestures.svg)](https://crates.io/crates/nativeview-gestures)
[![docs.rs](https://docs.rs/nativeview-gestures/badge.svg)](https://docs.rs/nativeview-gestures)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/gestures) · [API Reference](https://docs.rs/nativeview-gestures) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gestures)

Composable touch, pen, mouse, and trackpad gestures for [Native View Engine](https://docs.rs/nativeview).

Attach callback-bearing `view::Gesture`s to `view!` nodes via `view::NodeGestureExt`
(`view` feature), or compile [`NodeGestures`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/?search=NodeGestures) specs directly into the sparse `nv.gesture`
table ([`GestureTable`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/?search=GestureTable)). [`GestureEngineState`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/?search=GestureEngineState) evaluates tap, long-press, pan, swipe, pinch,
rotate, manual, and custom recognizers with arena disambiguation, cross-node [`GestureHandle`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/?search=GestureHandle)
relations, and zero steady-state allocations.

```rust
use nativeview_gestures::{GestureSpec, NodeGestures, PanConfig, TapConfig};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() -> Result<(), nativeview_gestures::GraphError> {
    let row_gestures = NodeGestures::new()
        .gesture(GestureSpec::exclusive([
            GestureSpec::tap(TapConfig::new().count(2)),
            GestureSpec::tap(TapConfig::new()),
        ]))
        .simultaneous_gesture(PanConfig::horizontal())
        .compile()?;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let row = tx.create();
    tx.set_children(NodeId::ROOT, &[row]);
    row_gestures.write(&mut tx, row);
    tx.commit_into(&mut ChangeSet::default());
    Ok(())
}
```

Runs inside host scenes on Skia desktop (`install_gestures` / `layout` feature), Web
(`nativeview-gestures-web`), and Flutter (`libnv_runtime`), with automatic surface-level
recognition fallback on hosts without a host gesture engine. See `docs/` for full guides.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
