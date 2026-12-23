<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-view`

[![crates.io](https://img.shields.io/crates/v/nativeview-view.svg)](https://crates.io/crates/nativeview-view)
[![docs.rs](https://docs.rs/nativeview-view/badge.svg)](https://docs.rs/nativeview-view)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-view) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/view)

`NodeStore`-native fine-grained Push-Pull UI view layer with zero virtual DOM overhead.

`nativeview-view` connects the reactive graph (`nativeview-reactive`) directly to columnar
`NodeStore` word tables (`nativeview-store` / `nativeview-tables` / `nativeview-style`). Every
signal update patches only the affected table words inside a single transaction—no VDOM tree
diffing, no string-encoded styles, and zero heap allocations on steady-state event bubbling.
Most application authors import this layer through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`nativeview::prelude::*`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/reactivity-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
  <img alt="Native View Engine Reactivity &amp; View Pipeline" src="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
</picture>

## Quick Start

Mount a reactive view tree onto a [`ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface), mutate a signal, and reconcile directly
into `NodeStore` with zero VDOM diffing:

```rust
use std::cell::Cell;
use std::rc::Rc;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_view::{Node, ReactiveSurface, Text};

let count_slot: Rc<Cell<Option<Signal<i32>>>> = Rc::new(Cell::new(None));
let slot = Rc::clone(&count_slot);
let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
    let count = Signal::new(0i32);
    slot.set(Some(count));
    Node::new()
        .style(TypedStyle::col().gap(8.0))
        .children(Text(move || format!("Count: {}", count.get())))
});

surface.reconcile(FrameId(1));
{
    let _enter = surface.runtime().enter();
    count_slot.get().unwrap().set(42);
}
let changes = surface.reconcile(FrameId(2));
assert!(!changes.is_empty());
let has_updated_text = surface.store().live_nodes().any(|id| {
    surface
        .store()
        .try_row::<TextContent>(id)
        .is_some_and(|t| t.text() == "Count: 42")
});
assert!(has_updated_text);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `macros` | **Yes** | Re-exports `view!`, `#[component]`, `#[derive(FlatState)]`, and `#[derive(ReactiveStore)]` from `nativeview-view-macros`. |
| `hot-reload` | No | Enables `HotPatchIndex` template-anchor registration and Tier-1 hot patching on [`ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface). |
| `probe` | No | Exposes `RenderProbe` mount/remove/effect/event counters on [`ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface). |

## Architecture & Key Types

- [`ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface) — owns a `NodeStore`, `ReactiveRuntime`, [`ChildGroupTree`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ChildGroupTree), and
  [`EventRegistry`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=EventRegistry) with a strict `poll_work` / `wait_for_work` / `reconcile` split.
- [`View`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=View), [`AnyView`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=AnyView), [`ChildrenFn`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ChildrenFn), & [`LazyChildren`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=LazyChildren) — zero-cost mountable UI traits
  and type-erased/repeatable child factories.
- [`Node`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Node), [`LeafNode`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=LeafNode), [`Text`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Text), & [`TextView`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=TextView) — direct `NodeStore` node builders sharing
  fast-lane style, layout, ARIA, identity, ref, and event modifiers.
- [`Prop`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Prop), [`OptProp`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=OptProp), [`TextProp`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=TextProp), & [`OptTextProp`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=OptTextProp) — 4-type marker-parameterized reactive
  prop system accepting literals, reactive handles, and closures without inference ambiguity.
- [`Show`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Show), [`Match`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Match), [`MatchSwitch`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=MatchSwitch), [`For`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=For), [`ForKeyed`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ForKeyed), [`KeyedRemount`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=KeyedRemount),
  [`SuspenseBoundary`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=SuspenseBoundary), & [`ErrorBoundary`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ErrorBoundary) — fine-grained control flow backed by
  [`ChildGroupTree`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ChildGroupTree) with zero wrapper nodes in `NodeStore`.
- [`RetainPolicy`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=RetainPolicy), [`For::retain`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=For%3A%3Aretain), & [`KeepAliveSwitch`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=KeepAliveSwitch) — keep views that leave the screen
  mounted but hidden, with suspended effects, instead of disposing them.
- [`Modifier`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=Modifier), [`ModifierList`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ModifierList), [`AriaProps`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=AriaProps), [`DragProps`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=DragProps), [`ScrollProps`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ScrollProps), &
  [`EventRegistry`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=EventRegistry) — composable table/event/accessibility modifiers with automatic scope
  cleanup.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
