# `nativeview-native-component`

Host-native components by name (React Native Fabric imports): nv.native_component table, typed view! bindings, per-host factory registries.. Spec-only root crate of `packages/modules/native-component`: it declares what the leaves
implement and depends on no backend or host.

## Key Public API

- `NativeComponent`: the `nv.native_component` node table the Rust leaves render.

## Leaves

`web/`, `skia/`, `apple/` (AppKit + UIKit: `NvNativeComponentRegistry` app registry, `make_native_component_view_component` plugin)
- `android/` (Android Views): `NvNativeComponentRegistry.shared().register(name, NvNativeComponentFactory)`; register `NvNativeComponentAndroidComponent` on the surface. The factory's `View` is owned by the host; `release` drops per-view state.
- `compose/` (Jetpack Compose): `NvNativeComponentComposeComponent` hosts the same registry's `View`s through `AndroidView`.
- `dart/` (pure Dart): table/policy mirrors, generic `NvNativeComponentRegistry<F>`.
- `flutter/`: `nvNativeComponents.register(name, (context, props, emit) => widget)`; add `NvNativeComponentFlutterOverlay()` to `NvCanvasView.overlays`.

Every leaf re-feeds changed props, recreates the view or widget when the name changes, sends `emit(name, data)` as a non-bubbling custom event, and shows the `Unregistered native component: <name>` placeholder, logged once per name, for unregistered names and names over the cap.

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-store`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-native-component
```
