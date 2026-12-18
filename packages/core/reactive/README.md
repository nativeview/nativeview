<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-reactive`

[![crates.io](https://img.shields.io/crates/v/nativeview-reactive.svg)](https://crates.io/crates/nativeview-reactive)
[![docs.rs](https://docs.rs/nativeview-reactive/badge.svg)](https://docs.rs/nativeview-reactive)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-reactive) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/reactive)

Pure, `!Send`, `NodeStore`-native Push-Pull reactive kernel for Native View Engine.

`nativeview-reactive` powers Native View Engine's zero-VDOM reactivity with owner-qualified
`Copy` handles, glitch-free Push-Pull memos, deterministic two-wave effects, stack-local 3-phase
scope disposal, a flat byte/word [`StateSlab`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=StateSlab) with verbatim snapshots and 3-way hot-reload
merging, and cross-thread [`SharedAtom`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SharedAtom) / [`SharedSignal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SharedSignal) bridges. Most applications access
these APIs through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
(`nativeview::reactive` / `nativeview::prelude::*`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/reactivity-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
  <img alt="Native View Engine Reactivity Flow" src="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
</picture>

## Quick Start

Create a [`ReactiveRuntime`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=ReactiveRuntime), allocate fine-grained [`Signal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=Signal)s, derive glitch-free [`Memo`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=Memo)s,
and react to updates with [`create_effect`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=create_effect):

```rust
use std::cell::Cell;
use std::rc::Rc;
use nativeview_reactive::{create_effect, FlushMode, Memo, ReactiveRuntime, Signal};

let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
rt.run(|| {
    let count = Signal::new(2i32);
    let doubled = Memo::new(move || count.get() * 2);

    let seen = Rc::new(Cell::new(0i32));
    let seen_cb = Rc::clone(&seen);
    create_effect(move || {
        seen_cb.set(doubled.get());
    });
    assert_eq!(seen.get(), 4);

    count.set(21);
    assert_eq!(seen.get(), 42);
});
```

Persist and restore [`StateSlab`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=StateSlab) state verbatim across reloads or restarts:

```rust
use nativeview_reactive::{FlushMode, ReactiveRuntime, Signal};

let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
let snapshot = rt1.run(|| {
    let theme = Signal::persisted("theme", String::from("light"));
    theme.set(String::from("dark"));
    rt1.dump_persisted_state()
});

let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
rt2.load_state_snapshot(&snapshot).expect("valid snapshot");
rt2.run(|| {
    let restored = Signal::persisted("theme", String::from("light"));
    restored.with_view(|s| assert_eq!(s, "dark"));
});
```

## Key Types & Modules

- [`ReactiveRuntime`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=ReactiveRuntime) & [`FlushMode`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=FlushMode) — thread-local runtime owning scopes, signals, memos, effects, and async tasks.
- [`Signal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=Signal), [`LocalSignal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=LocalSignal), [`StoredValue`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=StoredValue), [`ReadSignal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=ReadSignal), [`WriteSignal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=WriteSignal), & [`CopyProp`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=CopyProp) — owner-qualified `Copy` reactive handles.
- [`Memo`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=Memo), [`create_effect`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=create_effect), [`batch`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=batch), [`untrack`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=untrack), & [`flush`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=flush) — glitch-free Push-Pull dependency graph and deterministic flushes.
- [`StateSlab`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=StateSlab), [`FlatState`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=FlatState), & [`FlatStateOwned`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=FlatStateOwned) — pointer-free flat word/byte state storage with `XXH64` snapshots and 3-way hot-reload merge.
- [`ScopeId`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=ScopeId), [`create_child_scope`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=create_child_scope), [`dispose_scope`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=dispose_scope), [`provide_context`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=provide_context), & [`on_cleanup`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=on_cleanup) — deterministic hierarchical ownership.
- [`spawn`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=spawn), [`SurfaceWaker`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SurfaceWaker), & [`Task`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=Task) — scope-owned `!Send` async executor.
- [`ErrorContext`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=ErrorContext), [`SuspenseContext`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SuspenseContext), & [`SuspendGuard`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SuspendGuard) — error and suspense boundaries.
- [`SharedAtom`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SharedAtom), [`SharedSignal`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SharedSignal), & [`SharedAtomBridge`](https://docs.rs/nativeview-reactive/latest/nativeview_reactive/?search=SharedAtomBridge) — lock-free cross-thread / cross-surface reactive state.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
