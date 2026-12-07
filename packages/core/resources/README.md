<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-resources`

[![crates.io](https://img.shields.io/crates/v/nativeview-resources.svg)](https://crates.io/crates/nativeview-resources)
[![docs.rs](https://docs.rs/nativeview-resources/badge.svg)](https://docs.rs/nativeview-resources)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-resources) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/resources)

Capability-agnostic asset loading, font resolution, resource decoding, async worker pipelines,
zero-copy external-frame leases, and unified OS memory-pressure dispatch for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::resources` when `desktop` is enabled).
Depend on `nativeview-resources` directly when implementing custom [`AssetSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSource) schemes,
[`ResourceDecoder`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceDecoder) codecs, [`FontSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=FontSource) providers, [`external_frame::ExternalFrameSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=external_frame%3A%3AExternalFrameSource)
video/camera producers, or [`MemoryTrimParticipant`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=MemoryTrimParticipant) caches.

## Quick Start

Register an in-memory font face and trim caches cleanly through [`MemoryPressureHub`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=MemoryPressureHub):

```rust
use std::sync::Arc;
use nativeview_resources::{
    FontFaceData, FontQuery, FontSource, FontSourceChain, MemoryFontSource, MemoryPressureHub,
    MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant,
};

// Font resolution chain:
let mem_fonts = Arc::new(MemoryFontSource::new());
mem_fonts.register_face(FontFaceData::new("Inter", b"\x00\x01\x00\x00demo".to_vec()));
let fonts = FontSourceChain::with_sources([mem_fonts as Arc<dyn FontSource>]);
let face = fonts.load_font(&FontQuery::new("Inter")).unwrap().unwrap();
assert_eq!(face.family.as_ref(), "Inter");

// Memory-pressure trim broadcast:
struct DemoCache;
impl MemoryTrimParticipant for DemoCache {
    fn name(&self) -> &'static str { "demo-cache" }
    fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
        MemoryTrimOutcome { bytes_freed: 1024, entries_evicted: 4 }
    }
}
let hub = MemoryPressureHub::new();
let _guard = hub.register_scoped(Arc::new(DemoCache));
let report = hub.notify(MemoryPressureLevel::Moderate);
assert_eq!(report.bytes_freed, 1024);
```

## Architecture & Key Modules

- [`asset`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=asset) — Pluggable [`AssetSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSource) trait, copy-on-write [`AssetSourceChain`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSourceChain), symlink-safe
  path utilities, and native `file://` loader.
- [`decoder`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=decoder) — Typed [`ResourceDecoder`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceDecoder) trait and [`DecoderChain`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=DecoderChain) registry.
- [`font`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=font) — `wasm32`-clean [`FontSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=FontSource), [`FontSourceChain`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=FontSourceChain), [`FontFormat`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=FontFormat) sniffing, and
  [`MemoryFontSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=MemoryFontSource).
- [`pipeline`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=pipeline) — Generation-fenced [`AsyncResourceState`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AsyncResourceState), [`CoalescedWake`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=CoalescedWake), [`ResourceClock`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceClock),
  and native bounded [`ResourceWorkerPool`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceWorkerPool).
- [`external_frame`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=external_frame) — Zero-copy RAII external-frame leases, backpressure gate, latest-frame
  hub, and CPU YUV/HDR decoding.
- [`memory_pressure`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=memory_pressure) — Zero-alloc, deadlock-free [`MemoryPressureHub`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=MemoryPressureHub) broadcast coordinator.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
