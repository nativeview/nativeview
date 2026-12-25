<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-inspector`

[![crates.io](https://img.shields.io/crates/v/nativeview-inspector.svg)](https://crates.io/crates/nativeview-inspector)
[![docs.rs](https://docs.rs/nativeview-inspector/badge.svg)](https://docs.rs/nativeview-inspector)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/inspector) · [API Reference](https://docs.rs/nativeview-inspector) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/inspector)

Visual layout inspector data model for Native View Engine (`nativeview-inspector`).

Re-exports the platform-agnostic overlay bitflags ([`InspectorFlags`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=InspectorFlags)), box-model snapshots
([`InspectorNodeSnapshot`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=InspectorNodeSnapshot), [`CompactEdges`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=CompactEdges)), layout anomaly diagnostics
([`LayoutWarningFlags`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=LayoutWarningFlags)), and per-node recomposition heat tracker ([`InspectorHeatTracker`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=InspectorHeatTracker),
[`NodeHeat`](https://docs.rs/nativeview-inspector/latest/nativeview_inspector/?search=NodeHeat)) shared by the Skia (`nativeview-inspector-skia`) and Web
(`nativeview-inspector-web`) overlay leaves.

**Rust-only crate:** `nativeview-inspector` exposes internal `nativeview-layout` diagnostic
types consumed by the Rust Skia and Web backends and does not ship Swift, Kotlin, Dart, C++, or
TypeScript client bindings. For runtime inspection and foreign host integration, see
[DevTools & Runtime Plugins](https://nativeview.org/docs/guides/devtools) and
[Language SDKs](https://nativeview.org/docs/sdks).

## Quickstart

```rust
use nativeview_inspector::{
    CompactEdges, InspectorFlags, InspectorHeatTracker, LayoutWarningFlags,
};

fn main() {
    let flags = InspectorFlags::BOX_MODEL | InspectorFlags::LAYOUT_WARNINGS;
    assert!(flags.is_enabled());
    assert_eq!(CompactEdges([12.0, 16.0, 12.0, 16.0]).to_string(), "12/16");

    let warnings = LayoutWarningFlags::OVERFLOW_CLIP;
    assert!(warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP));

    let mut heat = InspectorHeatTracker::new();
    assert!(!heat.decay_frame());
}
```

## Platform Leaves

- **Skia (Desktop & Headless)**: `nativeview-inspector-skia` (`PaintLayer`, `SkiaInspector`).
- **Web (WASM)**: `nativeview-inspector-web` (`DomOverlayLayer`, `WebBackendInspectorExt`,
  `install_inspector_shortcut`).
- **Guides & Example**: Colocated guides live in `packages/modules/inspector/docs/` and a
  runnable desktop + Web showcase lives in `packages/modules/inspector/example/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
