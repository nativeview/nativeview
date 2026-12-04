# `nativeview-ui`

Accessible, themeable UI component library (`packages/framework/ui`, **Framework layer**) built directly on `nativeview-view`, `nativeview-reactive`, `nativeview-style`, `nativeview-i18n`, and `nativeview-interop` theme/focus contexts with zero external CSS.

## Key Public API

- `components::{VirtualList, VirtualListState, VirtualSlice, FenwickHeightTree, RowHeights, HeightsRevision, ScrollAlign}` and calendar/combobox/overlay widgets
- `focus::{FocusScope, FocusScopeProvider, FocusTrap, use_focus_scope}`
- `form::{FormState, FieldHandle, FieldState, ValidationToken}`, `theme`, `positioning`, `history`
- Optional `spatial-focus` feature (opt-in via `features = ["spatial-focus"]`): `spatial_focus` re-exporting `nativeview-tv`

```rust
use nativeview_ui::{FenwickHeightTree, RowHeights};

let heights = RowHeights::uniform(1_000, 40);
let tree = FenwickHeightTree::from_fn(1_000, |i| 32 + ((i % 4) as u32) * 8);
assert_eq!(heights.len(), tree.len());
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-app`, `nativeview-engine`, `nativeview-i18n`, `nativeview-interop`, `nativeview-reactive`, `nativeview-style`, `nativeview-view`, `nativeview-web-html`, `base64`, `wasm32`-gated `web-sys`, and optional `nativeview-tv` behind the opt-in `spatial-focus` feature (`criterion` is a native-only dev-dependency).
- **Must NOT depend on**: `dioxus-*`, `nativeview-dioxus`, `skia-safe`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-ui --all-features
cargo test -p nativeview-ui --features spatial-focus --test spatial_focus_tests
cargo test -p nativeview-ui --test virtual_list_perf_tests
cargo bench -p nativeview-ui --bench virtual_list_bench
```
