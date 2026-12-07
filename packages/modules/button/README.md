<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button`

[![crates.io](https://img.shields.io/crates/v/nativeview-button.svg)](https://crates.io/crates/nativeview-button)
[![docs.rs](https://docs.rs/nativeview-button/badge.svg)](https://docs.rs/nativeview-button)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button)

Semantic native button (`nv.button`) and unstyled pressable (`nv.pressable`) schemas for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-button` is a pure-spec capability module with zero backend or UI-kit dependencies.
It provides two orthogonal primitives:

- [`Button`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=Button) (`nv.button`) — mounts a real OS native button on native hosts (and `<button>` on
  Web / native-style button on Skia), carrying `label`, `variant`, `size`, `role`, `disabled`,
  `loading`, and optional `tint`.
- [`Pressable`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=Pressable) (`nv.pressable`) — unstyled interactive button semantics (native `<button>` with
  chrome reset on Web; native button a11y + focus + `Enter`/`Space` + `InteractionEvent::Press`
  on native hosts/Skia) while rendering arbitrary children identically across every platform.

## Quick Start

```rust
use nativeview_button::{Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, Pressable, PressableValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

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
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
