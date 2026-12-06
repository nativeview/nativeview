# `nativeview-native-component-skia`

Skia leaf of `nativeview-native-component` (Host-native components by name (React Native Fabric imports): nv.native_component table, typed view! bindings, per-host factory registries.).

## Key Public API

- `NativeComponentSkiaSystem`: the `SkiaTableSystem` of the `nv.native_component` table.
- `register(&mut SkiaTableRegistry)`: installs it on a renderer's table registry.

## Dependency Invariants

- Depends only on `nativeview-backend-skia`, `nativeview-native-component` and `nativeview-store`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-native-component-skia
```
