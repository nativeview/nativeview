<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-native-component`

[![crates.io](https://img.shields.io/crates/v/nativeview-native-component.svg)](https://crates.io/crates/nativeview-native-component)
[![docs.rs](https://docs.rs/nativeview-native-component/badge.svg)](https://docs.rs/nativeview-native-component)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-native-component) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/native-component)

Host-native components by name for [Native View Engine](https://docs.rs/nativeview).

`nativeview-native-component` defines the `nv.native_component` table ([`NativeComponent`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponent)) and
its binary [`NativeComponentProps`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponentProps) resource so applications can embed arbitrary host-registered
views—such as React Native Fabric components imported via `nv codegen import-rn` or custom
platform widgets—directly inside a NativeView scene.

Each host realizes rows through its own factory registry (`nativeview-native-component-skia`,
`nativeview-native-component-web`, Apple, Android, GTK, Qt, Windows, or Flutter). Unregistered
component names render a consistent magenta placeholder using [`placeholder_label`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=placeholder_label) and the
shared [`policy`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=policy) constants, while component events flow back to Rust as custom named events.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Integration" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Author a [`NativeComponent`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponent) row with binary `NvBinValue` props encoded via
[`NativeComponentProps::from_map`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponentProps%3A%3Afrom_map) into a `NodeStore`:

```rust
use nativeview_native_component::{
    NativeComponent, NativeComponentProps, NativeComponentValue,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let props = NativeComponentProps::from_map(|m| {
    m.key("mapType").str("satellite");
    m.key("showsCompass").bool(true);
})
.expect("encode props");

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
NativeComponentValue {
    component: "RNMapsAirMap".to_owned(),
    props: Some(props),
}
.write(&mut tx, node);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<NativeComponent>(node).expect("native component row");
assert_eq!(row.component(), "RNMapsAirMap");
assert!(!store.resource::<NativeComponentProps>(row.props()).unwrap().is_empty());
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `view` | [`NativeComponentView`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/struct.NativeComponentView.html) and `Callback` for mounting `nv.native_component` nodes inside `view!`. |

## Key Types & Modules

- [`NativeComponent`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponent) & [`NativeComponentValue`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponentValue) — sparse published `nv.native_component` table
  carrying the registered component name and encoded props handle.
- [`NativeComponentProps`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponentProps) — `FlatResource` wrapper for binary `NvBinValue` prop maps bounded by
  [`MAX_PROPS_BYTES`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=MAX_PROPS_BYTES).
- [`policy`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=policy) — cross-host limits and placeholder RGBA constants generated into every host leaf.
- [`placeholder_label`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=placeholder_label) & [`WEB_EVENT`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=WEB_EVENT) — shared diagnostics and browser event bridge constants.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
