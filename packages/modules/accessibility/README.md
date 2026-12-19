<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-accessibility`

[![crates.io](https://img.shields.io/crates/v/nativeview-accessibility.svg)](https://crates.io/crates/nativeview-accessibility)
[![docs.rs](https://docs.rs/nativeview-accessibility/badge.svg)](https://docs.rs/nativeview-accessibility)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/accessibility) · [API Reference](https://docs.rs/nativeview-accessibility) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/accessibility)

Platform-agnostic AccessKit accessibility tree projection, incremental `ChangeSet` diffing,
and epoch-guarded action translation over [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) for **Native View Engine**.

`nativeview-accessibility` projects `NodeStore` scenes into [`accesskit::TreeUpdate`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=accesskit%3A%3ATreeUpdate) batches
without coupling to any renderer: inactive bridges and opacity-only `COMPOSITE` frames perform
zero tree walks and zero heap allocations, targeted edits rebuild only dirty nodes in `O(dirty)`
time, and [`StoreEpoch`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=StoreEpoch)-tagged IDs reject stale in-flight assistive-technology actions after
store resets or hot reloads.

**Rust-only crate:** `nativeview-accessibility` couples directly to `NodeStore` and AccessKit
for the Skia desktop shell, Windows UI Automation bridge, and Web ARIA table attributes, so it
does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings. Native host backends
(Apple, Android, GTK4, Qt 6, Flutter, Web) map `NodeStore` accessibility tables directly to OS
accessibility APIs; see [Platform Hosts Overview](https://nativeview.org/docs/hosts/overview)
and [Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

```rust
use accesskit::{Action, ActionRequest, TreeId};
use nativeview_accessibility::{
    A11yAction, A11yGeometryProvider, AccessKitTreeBridge,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole};

struct StaticGeo;
impl A11yGeometryProvider for StaticGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<LayoutRect> {
        Some(LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 40.0 })
    }
}

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let button = tx.create();
    tx.set_children(NodeId::ROOT, &[button]);
    tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Save");
    tx.commit_into(&mut ChangeSet::default());

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let update = bridge.build_full_tree_update(&store, &StaticGeo, "App");
    assert!(update.nodes.len() >= 2);

    let req = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: bridge.encode_store_node_id(button),
        data: None,
    };
    let resolved = bridge.translate_action(&req).expect("valid action");
    assert_eq!(resolved.target, button);
    assert_eq!(resolved.action, A11yAction::Click);
}
```

## Platform Support

- **Desktop (Skia / winit)**: `hosts/skia-shell` wires [`AccessKitTreeBridge`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AccessKitTreeBridge) to `accesskit_winit`
  (VoiceOver on macOS, UI Automation on Windows, AT-SPI on Linux).
- **Windows (native shell)**: `nativeview-accessibility-windows` bridges `NvSceneView` snapshots
  to Windows UI Automation (`accesskit_windows`).
- **Web (WASM & SSR)**: `nativeview-accessibility-web` projects [`TableSemantics`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=TableSemantics) and
  [`SetSemantics`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=SetSemantics) onto DOM/SSR `aria-*` attributes alongside `nativeview-backend-web`.
- **macOS, iOS, GTK4, Qt 6, Android**: native backends read the same `NodeStore` semantic tables
  directly into `NSAccessibility`, `UIAccessibility`, `GtkAccessibleRole`, `QAccessible`, and
  `View.AccessibilityDelegate`.
- **Headless / CI**: run [`AccessKitTreeBridge`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AccessKitTreeBridge) with a custom [`A11yGeometryProvider`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yGeometryProvider) without a
  window or screen reader.

## Guides

See the [Accessibility module guides](https://nativeview.org/docs/modules/accessibility)
(`packages/modules/accessibility/docs/`) for full walkthroughs covering tree geometry and
overlays, roles and live regions, action translation and epochs, incremental diffing, and
platform wiring.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
