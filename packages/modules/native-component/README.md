<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-native-component`

[![crates.io](https://img.shields.io/crates/v/nativeview-native-component.svg)](https://crates.io/crates/nativeview-native-component)
[![docs.rs](https://docs.rs/nativeview-native-component/badge.svg)](https://docs.rs/nativeview-native-component)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/native-component) · [API Reference](https://docs.rs/nativeview-native-component) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/native-component)

Host-native components by name for [Native View Engine](https://docs.rs/nativeview).

`nativeview-native-component` defines the `nv.native_component` table ([`NativeComponent`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponent)) and
its binary [`NativeComponentProps`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=NativeComponentProps) resource so applications can embed host-registered views—such
as React Native Fabric components imported via `nv codegen import-rn` or custom platform
widgets—inside a NativeView scene.

## Quick Start

```rust
use nativeview_native_component::{
    NativeComponent, NativeComponentProps, NativeComponentValue,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() -> Result<(), nativeview_abi::DecodeError> {
    let props = NativeComponentProps::from_map(|m| {
        m.key("mapType").str("satellite");
        m.key("showsCompass").bool(true);
    })?;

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
    Ok(())
}
```

## Platforms & Feature Flags

Each host realizes `nv.native_component` rows through its own factory registry: Apple
(AppKit/UIKit and SwiftUI), Android (Views and Jetpack Compose), Web Custom Elements
(`nativeview-native-component-web`), Skia painters (`nativeview-native-component-skia`), GTK4,
Qt 6, Windows Win32, and Flutter. Unregistered or oversized names render the shared magenta
placeholder using [`placeholder_label`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=placeholder_label) and [`policy`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/?search=policy) constants.

Enable the optional `view` feature for `NativeComponentView`, `Callback`, and `TypedStyle` to
mount `nv.native_component` nodes reactively inside `view!`.

Full guides (view mounting, `nv codegen import-rn`, per-host registries, and headless testing)
live in `packages/modules/native-component/docs/` and on
[nativeview.org/docs/modules/native-component](https://nativeview.org/docs/modules/native-component).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
