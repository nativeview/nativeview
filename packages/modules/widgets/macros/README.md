# `nativeview-widgets-macros`

Procedural macros for `packages/modules/widgets` (`nativeview-widgets`):

- `#[widget_action(name = "...", reload = "...")]`: generates compile-time `ACTION_ID` (`xxh64(name)`) and `SCHEMA_HASH` (`xxh64` over name + argument types + toggle flag), canonical `NvEncode`/`NvDecode` argument binding, `#[toggle_value]` runtime `bool` splicing, and `WidgetActionRouter` registration descriptors.
- `#[widget_rpc(procedure = Proc, reload = "...")]`: generates compile-time RPC widget intent descriptors with optional `#[toggle_value]` splicing and zero runtime reflection or static-init registration.

## Verification

```bash
cargo test -p nativeview-widgets-macros -p nativeview-widgets
```
