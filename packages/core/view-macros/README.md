<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-view-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-view-macros.svg)](https://crates.io/crates/nativeview-view-macros)
[![docs.rs](https://docs.rs/nativeview-view-macros/badge.svg)](https://docs.rs/nativeview-view-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-view-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/view-macros)

Procedural macros for Native View Engine's zero-VDOM declarative view layer and flat reactive
state model: [`view!`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=view), [`#[component]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=component), [`#[derive(FlatState)]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=FlatState),
and [`#[derive(ReactiveStore)]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=ReactiveStore).

Most applications import these macros through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`use nativeview::prelude::*`)
or `nativeview-view::prelude::*`. This crate single-sources `view!` parsing and deterministic
`XXH64` `AnchorKey` hashing from `nativeview-view-syntax`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/reactivity-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
  <img alt="Native View Engine Reactivity &amp; View Macro Flow" src="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
</picture>

## Quick Start

Combine [`#[derive(ReactiveStore)]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=ReactiveStore), [`#[component]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=component), and
[`view!`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=view) to write fine-grained declarative UI with zero virtual DOM diffing:

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_view::prelude::*;

#[derive(ReactiveStore)]
struct CounterState {
    count: i32,
    label: String,
}

#[component]
fn CounterCard(state: CounterStateStore) -> impl View {
    view! {
        Node(test_id: "counter-card") {
            Text(move || format!("{}: {}", state.label().get(), state.count().get()))
        }
    }
}

let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
    let state = CounterState {
        count: 42,
        label: "Clicks".into(),
    }
    .into_store();
    CounterCard::new(state)
});
surface.reconcile(FrameId(1));
assert!(surface.store().live_nodes().count() >= 2);
```

## Macros at a Glance

| Macro | Kind | Purpose |
| :--- | :--- | :--- |
| [`view!`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=view) | Function-like | 1:1 typed builder sugar for `Node`, `Text`, components, string interpolation, and reactive `if` / `match` / `for ... key ...` |
| [`#[component]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=component) | Attribute | Turns a function into a lazy concrete `View` struct with child `ScopeId`, positional `::new(...)`, setters, and typestate `::builder()` |
| [`#[derive(FlatState)]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=FlatState) | Derive | Compact `u32`-word slab serialization with deterministic `XXH64` `TYPE_TAG` and zero-copy `<Name>View<'a>` projections |
| [`#[derive(ReactiveStore)]`](https://docs.rs/nativeview-view-macros/latest/nativeview_view_macros/?search=ReactiveStore) | Derive | Generates a `Copy` `<Name>Store` handle with per-field reactive `FieldSignal`s and `#[ephemeral]` non-persisted fields |

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
