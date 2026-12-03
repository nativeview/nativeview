# `nve-widgets-macros`

Procedural macros for `packages/modules/widgets` (`nve-widgets`):

- `#[widget_action(name = "...", reload = "...")]`: generates compile-time `ACTION_ID` (`xxh64(name)`) and `SCHEMA_HASH` (`xxh64` over name + argument types + toggle flag), canonical `NveEncode`/`NveDecode` argument binding, `#[toggle_value]` runtime `bool` splicing, and `WidgetActionRouter` registration descriptors.
- `#[widget_rpc(procedure = Proc, reload = "...")]`: generates compile-time RPC widget intent descriptors with optional `#[toggle_value]` splicing and zero runtime reflection or static-init registration.

## Verification

```bash
cargo test -p nve-widgets-macros -p nve-widgets
```
