<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-app`

[![crates.io](https://img.shields.io/crates/v/nativeview-app.svg)](https://crates.io/crates/nativeview-app)
[![docs.rs](https://docs.rs/nativeview-app/badge.svg)](https://docs.rs/nativeview-app)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-app) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/app)

Thin C ABI and host-bridge application adapter over `nativeview-reactive`, `nativeview-view`,
and `nativeview-engine`.

`nativeview-app` bridges a reactive [`nativeview_view::ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface) to Native View
Engine's host runtime traits ([`nativeview_engine::RuntimeApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=RuntimeApp) and
[`nativeview_engine::NvApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=NvApp)), wiring coalesced async wakeups, typed host props, outbound host
events, imperative commands, direct host services, multi-surface routing, and atomic
`StateSlab` persistence. Most applications access these types via the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`nativeview::app` /
`nativeview::prelude::*`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

## Quick Start

Wrap any declarative `view!` root in [`ReactiveRuntimeApp`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveRuntimeApp) to drive layout, events, and
reactive updates through [`nativeview_engine::RuntimeApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=RuntimeApp):

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::prelude::*;
use nativeview_engine::RuntimeApp;
use nativeview_tables::tables::TextContent;

let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
    let props = use_host_props();
    view! {
        Node(test_id: "root") {
            Text(move || props.get_str("title").unwrap_or_else(|| "Untitled".into()))
        }
    }
});

let _frame = app.render_frame(FrameId(1));
assert!(app.surface().store().live_nodes().count() >= 2);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :--- | :--- |
| `hot-reload` | No | Enables live Tier-1 `AnchorKey` hot-patching through `nativeview-hot-reload` |

## Key Types & Modules

- [`ReactiveRuntimeApp`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveRuntimeApp) — zero-serialization in-process [`nativeview_engine::RuntimeApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=RuntimeApp)
  adapter with coalesced [`nativeview_engine::WakeBridge`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=WakeBridge) wakeups and state snapshots.
- [`ReactiveSurfaceApp`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveSurfaceApp) & [`ReactiveAppSpec`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveAppSpec) — reusable [`nativeview_engine::NvApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=NvApp)
  wrapper for `export_nv_app!` / `cdylib` and embedded hosts.
- [`MultiSurface`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=MultiSurface), [`ReactiveMultiSurfaceApp`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveMultiSurfaceApp), & [`create_multi_surface`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=create_multi_surface) — multi-window and
  route-keyed surface coordination.
- [`HostProps`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=HostProps), [`HostEventEmitter`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=HostEventEmitter), & [`HostCommands`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=HostCommands) — reactive host-to-guest props,
  outbound custom events, and imperative command queues.
- [`DirectHostHandle`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=DirectHostHandle) & [`DirectEventBus`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=DirectEventBus) — zero-copy `NV_IFACE_DIRECT_HOST` service calls
  and retained host event subscriptions.
- [`ReactiveStateFile`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=ReactiveStateFile) — crash-atomic `StateSlab` snapshot persistence.
- [`WakeScheduler`](https://docs.rs/nativeview-app/latest/nativeview_app/?search=WakeScheduler) — target-independent coalesced microtask/macrotask pump state machine.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
