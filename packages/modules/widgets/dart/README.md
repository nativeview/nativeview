# nativeview_widgets_dart

Dart and Flutter Direct-First Hybrid FFI host bindings (`WidgetsHostHostRegistration`, `HybridWidgetsHostHost`) and generated sparse word-table mirrors (`WidgetStyleTable`, `WidgetActionTable`) for `packages/modules/widgets`.

- Import `package:nativeview_widgets_dart/nativeview_widgets_dart.dart` (or `ffi.dart`) on native Dart/Flutter hosts.
- Import `package:nativeview_widgets_dart/web.dart` for pure-Dart web-safe types, wire/binary codecs, and table constants with zero `dart:ffi`.

## Verification

```sh
dart pub get
cd packages/modules/widgets/dart && dart analyze && dart test
```
