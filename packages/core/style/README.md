# `nativeview-style`

Framework-agnostic `TypedStyle` (aliased as `Style`) builder and direct `NodeStore` word-table applier.

## Design

- **Zero CSS string parsing**: Writes directly into `Layout`, `Visual`, `Typography`, `GridLayout`, `GridItem`, `Scroll`, `Transform`, `Interaction`, and `Responsive` word tables on `nativeview_store::Transaction`.
- **Copy-on-write rule sharing**: `state_rules`, `responsive`, and `container_rules` live in `Option<Arc<Vec<...>>>` mutated via `Arc::make_mut` — zero heap allocations when empty, zero extra allocations while chaining `.on_hover_with().on_active_with()`, and zero-allocation `Arc::clone` on reactive toggles.
- **Complete `StyleOverrideMask`**: Masks out overridden `LayoutMask`, `StyleMask`, `LayoutExtMask`, `Transform`, `ShowOn`, and `StyleExtension` color channels (`STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER`) in O(1) across `apply_to_tx_with_prev`, `clear_diff_from`, `StyleExtension::apply_to_tx`, and `StyleExtension::clear_from`, so reactive style updates never clobber standalone fast-lane modifiers.
- **Zero framework or module dependencies**: Depends only on `nativeview-abi` (`default-features = false`), `nativeview-store`, and `nativeview-tables`.
