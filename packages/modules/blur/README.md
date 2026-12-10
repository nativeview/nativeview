<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-blur`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/blur) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/blur)

Declarative backdrop blur surface table (`nv.blur_surface`) and `BlurMaterial` tiers for
frosted glass cards, toolbars, and overlays across Web, Desktop Skia, Apple, Android, Windows,
Linux, Qt, and Flutter.

## Quickstart

```rust
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.edit::<BlurSurface>(card)
        .material(BlurMaterial::Regular)
        .intensity(0.75)
        .tint(Some(Rgba::new(241, 245, 249, 46)));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let row = store.try_row::<BlurSurface>(card).expect("BlurSurface row attached");
    assert_eq!(row.material().blur_radius_px(row.intensity()), 12.0);
}
```

## Platform Support

Platform leaf adapters live in sibling directories (`web/`, `skia/`, `apple/`, `swiftui/`,
`android/`, `compose/`, `windows/`, `gtk/`, `qt/`, `cxx/`, `dart/`, `flutter/`) and map
`BlurSurface` to CSS `backdrop-filter`, Skia `SaveLayerRec::backdrop`, AppKit
`NSVisualEffectView`, UIKit `UIVisualEffectView`, Android `RenderEffect`, Direct2D
`CLSID_D2D1GaussianBlur`, GSK `gtk_snapshot_push_blur`, Qt 6, and Flutter
`BackdropFilterLayer`.

See the [Backdrop Blur guide](https://nativeview.org/docs/modules/blur) for recipes, platform
fallback details, and headless testing patterns.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
