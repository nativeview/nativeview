# `nativeview-native-component-web`

Web leaf of `nativeview-native-component` (Host-native components by name (React Native Fabric imports): nv.native_component table, typed view! bindings, per-host factory registries.).

## Key Public API

- `NativeComponentWebSystem`: the `WebTableSystem` of the `nv.native_component` table.
- `register(&mut WebTableRegistry)`: installs it on a renderer's table registry.

## Dependency Invariants

- Depends only on `nativeview-backend-web`, `nativeview-native-component` and `nativeview-store`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-native-component-web
```
