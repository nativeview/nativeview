<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-native-component-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-native-component-web.svg)](https://crates.io/crates/nativeview-native-component-web)
[![docs.rs](https://docs.rs/nativeview-native-component-web/badge.svg)](https://docs.rs/nativeview-native-component-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-native-component-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/native-component/web)

Web and SSR leaf for [`nativeview-native-component`](https://docs.rs/nativeview-native-component)
in [Native View Engine](https://docs.rs/nativeview).

Realizes `nv.native_component` nodes as app-registered Web Custom Elements through
[`WebTableRegistry`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=WebTableRegistry). Map each host component name to a Custom Element tag defined via
`customElements.define` using [`NativeComponentWebSystem::with_element`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=NativeComponentWebSystem%3A%3Awith_element). On WASM targets the
leaf assigns the encoded `NvBinValue` props buffer to `el.nvProps` (`Uint8Array`) on every
commit and bridges bubbling `nv-native-component` `CustomEvent`s back into NativeView custom
events. A module can use its own custom element name directly when it starts with `nv-`.
Other unregistered names render the shared magenta placeholder (both in SSR and live DOM)
and log a single warning per name.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Map component names to Custom Element tags and install the leaf on a [`WebTableRegistry`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=WebTableRegistry):

```rust
use nativeview_backend_web::WebTableRegistry;
use nativeview_native_component_web::{register, NativeComponentWebSystem};

let system = NativeComponentWebSystem::new()
    .with_element("MapView", "app-map-view")
    .with_element("VideoPlayer", "app-video-player");

let mut registry = WebTableRegistry::new();
register(&mut registry, system);
```

## Key Types & Functions

- [`NativeComponentWebSystem`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=NativeComponentWebSystem) — [`WebTableSystem`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=WebTableSystem) implementation resolving component names to
  Custom Element tags, SSR attributes, placeholder markup, and live WASM property/event bridges.
- [`register`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=register) — installs [`NativeComponentWebSystem`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=NativeComponentWebSystem) onto a [`WebTableRegistry`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=WebTableRegistry).
- [`placeholder_css`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=placeholder_css) — generates inline CSS matching the shared placeholder colors.
- [`COMPONENT_ATTR`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=COMPONENT_ATTR) & [`UNREGISTERED_ATTR`](https://docs.rs/nativeview-native-component-web/latest/nativeview_native_component_web/?search=UNREGISTERED_ATTR) — DOM data attributes emitted during SSR and live
  commits.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
