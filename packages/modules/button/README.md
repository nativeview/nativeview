<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button`

[![crates.io](https://img.shields.io/crates/v/nativeview-button.svg)](https://crates.io/crates/nativeview-button)
[![docs.rs](https://docs.rs/nativeview-button/badge.svg)](https://docs.rs/nativeview-button)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/button) · [API Reference](https://docs.rs/nativeview-button) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button)

Native button (`nv.button`) and unstyled pressable (`nv.pressable`) primitives for
[Native View Engine](https://nativeview.org).

`nativeview-button` is a pure-spec capability module with zero backend or UI-kit dependencies:

- [`Button`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=Button) (`nv.button`) — mounts a platform-native button control (`<button>` on Web,
  `NSButton`/`UIButton`/SwiftUI `Button` on Apple, `BUTTON` HWND on Windows, `GtkButton` on
  Linux, `QPushButton`/`QQuickPaintedItem` on Qt, `android.widget.Button`/Material 3 `Button`
  on Android, Material buttons on Flutter, and a rounded button on Skia) with `label`,
  `variant`, `size`, `role`, `disabled`, `loading`, and optional `tint`.
- [`Pressable`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=Pressable) (`nv.pressable`) — attaches native button accessibility, focus, keyboard
  activation, and `disabled`/`loading` semantics to arbitrary custom-styled children without
  imposing platform chrome.

Enable the optional `layout` feature to register `ButtonMeasureHook` on `LaidOutScene` for
zero-allocation intrinsic label measurement.

## Quick Start

```rust
use nativeview_button::{
    Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, Pressable, PressableValue,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    let press = tx.create();
    tx.set_children(NodeId::ROOT, &[btn, press]);

    ButtonValue {
        label: "Save".to_owned(),
        variant: ButtonVariant::Primary,
        size: ButtonSize::Md,
        role: ButtonRole::Submit,
        disabled: false,
        loading: false,
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, btn);

    PressableValue {
        role: ButtonRole::Button,
        disabled: false,
        loading: false,
    }
    .write(&mut tx, press);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Button>(btn).expect("button row");
    assert_eq!(row.label(), "Save");
    assert_eq!(row.variant(), ButtonVariant::Primary);
    assert_eq!(row.role(), ButtonRole::Submit);
    assert!(store.try_row::<Pressable>(press).is_some());
}
```

## Guides

See the [Button & Pressable module docs](https://nativeview.org/docs/modules/button) for
installation, `view!` usage, policy tokens, styling overrides, accessibility, and headless
testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
