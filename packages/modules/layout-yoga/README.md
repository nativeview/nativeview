<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-layout-yoga`

[![crates.io](https://img.shields.io/crates/v/nativeview-layout-yoga.svg)](https://crates.io/crates/nativeview-layout-yoga)
[![docs.rs](https://docs.rs/nativeview-layout-yoga/badge.svg)](https://docs.rs/nativeview-layout-yoga)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/layout-yoga) · [API Reference](https://docs.rs/nativeview-layout-yoga) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/layout-yoga)

Opt-in React Native Yoga C++20 [`nativeview_layout::StoreLayoutEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=StoreLayoutEngine) for `native-view-engine`.

When built with Yoga C++20 sources (from `RN_REACT_COMMON_DIR`, `RN_COMMON_DIR`, or the cache
populated by `scripts/fetch-yoga.sh`), `build.rs` compiles `facebook/yoga` and links
[`YogaLayoutEngine`](https://docs.rs/nativeview-layout-yoga/latest/nativeview_layout_yoga/?search=YogaLayoutEngine) directly to `NodeStore` word tables with `TextMeasurer` and
`LeafMeasureHook` callbacks. Without Yoga sources, or on `wasm32` / `NV_DISABLE_YOGA=1`, the
crate still compiles cleanly with [`YogaLayoutEngine::is_available()`](https://docs.rs/nativeview-layout-yoga/latest/nativeview_layout_yoga/?search=YogaLayoutEngine%3A%3Ais_available) returning `false` and
[`YogaLayoutEngine::new()`](https://docs.rs/nativeview-layout-yoga/latest/nativeview_layout_yoga/?search=YogaLayoutEngine%3A%3Anew) returning [`YogaUnavailableError`](https://docs.rs/nativeview-layout-yoga/latest/nativeview_layout_yoga/?search=YogaUnavailableError).

**Rust-only crate:** `nativeview-layout-yoga` is an internal `StoreLayoutEngine` adapter that
runs inside the Rust runtime before scene publication and does not ship Swift, Kotlin, Dart,
C++, or TypeScript client bindings. Native host shells read the published `LayoutRect` values
directly; see [Language SDKs](https://nativeview.org/docs/sdks).

# Quickstart

```rust
use nativeview_engine::Viewport;
use nativeview_layout::StoreLayoutEngine;
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let child = {
    let mut tx = store.tx();
    let child = tx.create();
    tx.edit::<Layout>(child)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.set_children(NodeId::ROOT, &[child]);
    tx.commit_into(&mut changes);
    child
};

if YogaLayoutEngine::is_available() {
    let mut engine = YogaLayoutEngine::new()?;
    engine.sync_changes(&store, &changes);
    engine.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 },
    );
    let rect = engine.layout_of(child).expect("child rect");
    assert_eq!((rect.width, rect.height), (120.0, 40.0));
}
```

# Platforms & Guides

Supported on macOS, Linux, Windows, iOS, and Android via `cc` C++20 builds, and in headless
tests. On Web (`wasm32`), `YogaLayoutEngine` compiles in stub mode; use `TaffyStoreLayout`.

See the guides in `packages/modules/layout-yoga/docs/` (`index.mdx`, `getting-started.mdx`,
`measurement-and-caching.mdx`, and `testing-and-platforms.mdx`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
