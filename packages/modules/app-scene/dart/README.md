# nativeview_app_scene_dart

Dart and Flutter Direct-First Hybrid FFI host bindings (`AppSceneHostRegistration`, `HybridAppSceneHost`) for `packages/modules/app-scene`.

- Import `package:nativeview_app_scene_dart/nativeview_app_scene_dart.dart` (or `ffi.dart`) on native Dart/Flutter hosts.
- Import `package:nativeview_app_scene_dart/web.dart` for pure-Dart web-safe types and wire/binary codecs with zero `dart:ffi`.

## Verification

```sh
dart pub get
cd packages/modules/app-scene/dart && dart analyze && dart test
```
