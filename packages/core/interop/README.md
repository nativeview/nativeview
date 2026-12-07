<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-interop`

[![crates.io](https://img.shields.io/crates/v/nativeview-interop.svg)](https://crates.io/crates/nativeview-interop)
[![docs.rs](https://docs.rs/nativeview-interop/badge.svg)](https://docs.rs/nativeview-interop)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-interop) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/interop)

Universal framework-compatibility orchestration layer for Native View Engine.

`nativeview-interop` enables embedding Native View Engine surfaces cleanly inside any host
framework (React Native Fabric, Flutter, SwiftUI/UIKit, Jetpack Compose, Web DOM, or native
desktop shells) with a unified surface lifecycle ([`SurfaceOrchestrator`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SurfaceOrchestrator)), inherited theme
and environment propagation ([`ThemeContext`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=ThemeContext), [`SurfaceEnvironment`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SurfaceEnvironment)), memoized layout
negotiation (`layout`), binary pub/sub channels (`channel`), multi-window / flyout lifecycle
management (`window`), extensible environment traits (`traits`), offline-first CRDTs (`crdt`),
3-way divergence reconciliation (`reconcile`), and sandboxed plugin hosting (`plugin-host`).
Most application authors consume these primitives via the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture Overview" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

## Quick Start

Orchestrate a parent/child surface hierarchy and propagate theme updates across framework
boundaries via [`InteropRuntime`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=InteropRuntime):

```rust
use nativeview_interop::{
    ColorScheme, FrameworkKind, InteropRuntime, LifecycleState, SurfaceEnvironment, ThemeContext,
};

let mut runtime = InteropRuntime::new();
let root = runtime
    .register_root(FrameworkKind::SwiftUI, "HostScreen", SurfaceEnvironment::default())
    .unwrap();
let child = runtime
    .register_child(root, FrameworkKind::Nv, "EmbeddedChart")
    .unwrap();

// Propagate dark theme down the entire surface tree.
let updated = runtime.set_theme(root, ThemeContext::dark()).unwrap();
assert_eq!(updated, vec![root, child]);
assert_eq!(
    runtime.surfaces().get(child).unwrap().environment.theme.color_scheme,
    Some(ColorScheme::Dark)
);

// Tear down cleanly in bottom-up order.
let torn_down = runtime.destroy_surface_cascade(root).unwrap();
assert_eq!(torn_down.len(), 2);
assert_eq!(torn_down[0].surface_id, child);
assert_eq!(torn_down[1].surface_id, root);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `crdt` | **Yes** | Hybrid Logical Clock, LWW register, G/PN counters, OR-Set, RGA list, and `XXH64`-verified binary `NvCrdtDelta` wire framing. |
| `traits` | **Yes** | Zero-allocation built-in & custom `TraitKey` environment store with breakpoint-only viewport revisions. |
| `window` | **Yes** | Multi-window / flyout `WindowManager`, presentation modes, and zero-alloc flyout anchor placement. |
| `plugin-host` | **Yes** | Sandboxed in-process and hot-swappable `cdylib` plugin host (`NvPluginHost`). |
| `channel` | **Yes** | Zero-copy binary pub/sub and retained shared-state bus (`NvChannelBus`). |
| `layout` | **Yes** | Memoized cross-framework box-constraint layout negotiation (`LayoutNegotiator`). |
| `reconcile` | **Yes** | Generic 3-way state divergence reconciler (`StateReconciler`). |
| `reactive` | No | Bridges `TraitStore` and `TraitScopeContext` into `nativeview-reactive` signals (enables `traits`). |

## Architecture & Key Types

- [`InteropRuntime`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=InteropRuntime) — unified facade keeping [`SurfaceOrchestrator`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SurfaceOrchestrator) and all enabled
  subsystems strictly synchronized on cascade teardown.
- [`surface`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=surface) — generational surface registry ([`SurfaceOrchestrator`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SurfaceOrchestrator)), [`ThemeContext`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=ThemeContext),
  [`SafeAreaInsets`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SafeAreaInsets), and [`SurfaceEnvironment`](https://docs.rs/nativeview-interop/latest/nativeview_interop/?search=SurfaceEnvironment) inheritance/override propagation.
- `channel` — O(N) binary pub/sub and retained state bus (`NvChannelBus`).
- `layout` — box constraints (`SizeConstraints`), baseline metrics, and memoized
  `LayoutNegotiator`.
- `traits` — 19 compact `Copy` built-in traits (`BuiltinTraits`), extensible `TraitKey`,
  short-circuiting `TraitResolver`, and breakpoint-only `TraitStore`.
- `window` — single-source `SurfaceId`-keyed `WindowManager`, `SurfacePresentation`, and
  flyout geometry solver.
- `crdt` & `reconcile` — convergent CRDT data structures (`HlcClock`, `LwwRegister`, `OrSet`,
  `RgaList`, `NvCrdtDelta`) and 3-way divergence reconciliation (`StateReconciler`).
- `plugin_host` — panic-isolated, capability-checked `NvPluginHost` with transactional hot-swap.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
