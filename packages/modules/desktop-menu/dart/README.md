# nativeview_desktop_menu_dart

Dart and Flutter Direct-First Hybrid FFI host bindings (`DesktopMenuHostRegistration`, `HybridDesktopMenuHost`) for `packages/modules/desktop-menu`.

- Import `package:nativeview_desktop_menu_dart/nativeview_desktop_menu_dart.dart` (or `ffi.dart`) on native Dart/Flutter hosts.
- Import `package:nativeview_desktop_menu_dart/web.dart` for pure-Dart web-safe types and wire/binary codecs with zero `dart:ffi`.

## Verification

```sh
dart pub get
cd packages/modules/desktop-menu/dart && dart analyze && dart test
```
