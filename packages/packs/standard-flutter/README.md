# `nativeview_standard_flutter` — Standard Flutter Pack

Composes the module-free Flutter backend (`packages/backends/flutter`, `package:nativeview_flutter`)
with the Wave 1 standard component painter and overlay leaves
(`packages/modules/{charts,date-text,gauge,image,progress,svg,text-input,toggle}/flutter`,
registered via `registerStandardFlutterPainters` / `createStandardFlutterScenePainter`), the 6 Direct-FFI OS
module leaves (`packages/modules/{clipboard,filesystem,haptics,linking,secure-store,system-env}/dart`),
Flutter SDK adapters, and the optional `libnv_os_modules` native C-ABI loader.

- **Direct-FFI OS modules** (`NvDirectOsModules`): registers all 6 OS leaves (or native
  `libnv_os_modules` ops via `NativeOsModulesLibrary`) onto `NvRuntimeApi` (`register_host_ops`,
  `unregister_host_ops`, `direct_async_done`, `direct_event_emit`), binding Flutter `Clipboard`,
  `dart:io` + `MethodChannel` file pickers, `HapticFeedback`, incoming `WidgetsBindingObserver` /
  `MethodChannel` deep links (with external `openUrl` / `canOpenUrl` returning honest `Unsupported` /
  `false` unless `openUrlHandler` or `enableLinkingChannelLauncher: true` with a native
  `io.github.nativeview.linking` handler is bound), opt-in OS keychain/keystore delegates (zero plaintext disk
  fallback), and live `PlatformDispatcher` / `WidgetsBindingObserver` theme & locale snapshots.
- **Threading & `nv pair` constraints**:
  - Sync and async-start Dart host thunks use `NativeCallable.isolateLocal`, so attached Rust apps
    **must** invoke Direct-FFI ops on the owning Flutter UI isolate thread driving `libnv_runtime`
    (`cancel` uses `NativeCallable.listener` and is cross-thread safe).
  - Outbound `DirectEventHub` push events work over `nv pair`, while `wire_to_direct_*` RPC
    bridges are intentionally not registered over Dart `isolateLocal` ops tables.
  - Teardown order is enforced mechanically for tracked sessions (`registerOnSession` /
    `registerOnController` / `trackSession`): always dispose controllers/sessions **before**
    calling `osModules.unregisterAll()` or `osModules.dispose()`.

## Quickstart

```dart
import 'dart:ffi' as ffi;
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

final controller = NvCanvasController.open(
  app: ffi.DynamicLibrary.open('libnativeview_example_kitchen_sink.dylib'),
);
final osModules = NvDirectOsModules()..registerOnController(controller);
// ...
// Preferred: let NvCanvasView / NvPairedSurface own and dispose its internal NvScenePainter.
NvCanvasView(
  controller: controller,
  tablePainters: standardFlutterTablePainters(),
);
// Or, when sharing an explicit painter across views, store it in State and call painter.dispose()
// in State.dispose():
//   final _painter = createStandardFlutterScenePainter();
//   NvCanvasView(controller: controller, painter: _painter);
//
// On teardown (owning UI isolate):
// controller.dispose();
// osModules.dispose();
```

## Verification

```bash
cargo build -p nativeview-runtime-cdylib -p nativeview-host-fixtures
cmake -S cxx/os-modules -B cxx/os-modules/build -DCMAKE_BUILD_TYPE=Debug -DNV_HOST_CXX_BUILD_TESTS=OFF
cmake --build cxx/os-modules/build
(cd packages/packs/standard-flutter && flutter pub get && flutter analyze --fatal-infos && flutter test)
```
