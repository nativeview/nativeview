<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-widgets`

[![crates.io](https://img.shields.io/crates/v/nativeview-widgets.svg)](https://crates.io/crates/nativeview-widgets)
[![docs.rs](https://docs.rs/nativeview-widgets/badge.svg)](https://docs.rs/nativeview-widgets)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/widgets) · [API Reference](https://docs.rs/nativeview-widgets) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/widgets)

Cross-platform home-screen widgets, lock-screen accessories, and Live Activities core for
Native View Engine. Define a [`WidgetDomain`](https://docs.rs/nativeview-widgets/latest/nativeview_widgets/?search=WidgetDomain) and interactive `#[widget_action]` /
`#[widget_rpc]` handlers once in Rust, share state lock-free between your main app and
widget extensions through [`WidgetOutboxStore`](https://docs.rs/nativeview-widgets/latest/nativeview_widgets/?search=WidgetOutboxStore), and publish budget-checked widget scenes via
[`WidgetProducer`](https://docs.rs/nativeview-widgets/latest/nativeview_widgets/?search=WidgetProducer) and [`WidgetScenePublisher`](https://docs.rs/nativeview-widgets/latest/nativeview_widgets/?search=WidgetScenePublisher).

## Quickstart

```rust
use nativeview_codec::NvCodec;
use nativeview_widgets::{
    widget_action, WidgetActionBinding, WidgetActionRequest, WidgetActionRouter, WidgetDomain,
    WidgetOutboxStore,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, NvCodec)]
struct CounterDomain {
    count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
enum CounterOp {
    Add(u32),
}

impl WidgetDomain for CounterDomain {
    type Op = CounterOp;
    fn apply(&mut self, op: &Self::Op) {
        match op {
            CounterOp::Add(n) => self.count += n,
        }
    }
}

#[widget_action(name = "crate_doc.v1.add", reload = "counter")]
fn add(n: u32) -> CounterOp {
    CounterOp::Add(n)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("nv-widgets-libdoc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let router = WidgetActionRouter::builder()
        .action::<CounterDomain>(add::descriptor())
        .build()?;
    let call = add(2);
    let spec = call.spec();
    router.dispatch(
        &dir,
        &WidgetActionRequest {
            action_id: spec.action_id,
            schema_hash: spec.schema_hash,
            payload: call.payload_bytes().to_vec(),
            toggle_value: None,
            now_ns: 1_700_000_000_000_000_000,
        },
    )?;
    let folded = WidgetOutboxStore::new(&dir).fold_state::<CounterDomain>(1_700_000_000_000_000_000)?;
    assert_eq!(folded.domain.count, 2);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
```

## Platform Support

Supported on iOS (WidgetKit + ActivityKit), macOS (WidgetKit), Android (`AppWidgetProvider` +
Android 16+ Live Updates), Windows 11 (MSIX `IWidgetProvider` + Adaptive Cards 1.5), Web
preview (`nativeview-widgets-web`), Dart/Flutter (`nativeview_widgets_dart`), and headless
`cargo test`.

See the guides in `docs/` (`index.mdx`, `domain-and-outbox.mdx`, `actions-and-rpc.mdx`,
`producers-and-timelines.mdx`, `live-activities.mdx`, `testing-and-ffi.mdx`) for full recipes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
