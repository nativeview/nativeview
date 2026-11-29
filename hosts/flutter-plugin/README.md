# `nve_flutter` — Native View Engine host for Flutter

Runs an NVE app on `libnve_runtime` and renders it on Flutter's own `Canvas` (zero PlatformViews)
through `package:nve_host` (`packages/core/host-dart`).

```
Flutter widget tree
  ├── NveCanvasView        RenderBox: layout at its size, paint, input, semantics
  │     └── NveCanvasController ──► RuntimeSession (dart:ffi) ──► libnve_runtime
  │                                    ├── attached app (nve_get_interface)
  │                                    ├── live pairing (nve://pair)
  │                                    └── NVE2 replay
  └── NvePairedSurface     pairing controls + NveCanvasView
```

- **Painting** reads the published scene tables directly (`NveScenePainter`): fills, borders,
  radius, opacity, visibility, overflow clip, `z_index`, transforms, inherited typography, text,
  text inputs, images, and scroll shifts. Module tables paint through `NveTablePainter`s
  (`NveCanvasTablePainter` for flat `nve.res.draw_list` draw lists).
- **Input**: pointer down/move/up and press go to the runtime's hit-test target; wheel and drag
  (past touch slop) scroll the deepest scroll container via `scroll_by`.
- **Semantics**: `Accessibility` roles/states/labels, text, inputs (masked when secure), images,
  and press targets, with taps routed back as presses.
- **Commands** (`NveCanvasController.sendCommand`) are root `Custom` events.

- **Runtime hooks**: `setProps` forwards host props (`set_props`), `onAppEvent` receives events
  the app emitted (`drain_emitted_events`, drained after every tick), and painters resolve image
  sources and module draw lists through `resources` (`resource_payload`, borrowed per scene read).
- **Direct-FFI OS modules** (`NveDirectOsModules`): wires all 6 standalone Dart OS module leaves
  (`packages/modules/{clipboard,filesystem,haptics,linking,secure-store,system-env}/dart`) onto
  `NveRuntimeApi` v8 (`register_host_ops`, `unregister_host_ops`, `direct_async_done`,
  `direct_event_emit`), binding Flutter `Clipboard`, `dart:io` + `MethodChannel` file pickers,
  `HapticFeedback`, incoming `WidgetsBindingObserver` / `MethodChannel` deep links (with external
  `openUrl` / `canOpenUrl` returning honest `Unsupported` / `false` unless `openUrlHandler` or
  `enableLinkingChannelLauncher: true` with a native `dev.nve.linking` handler is bound), opt-in
  OS keychain/keystore delegates (zero plaintext disk fallback), and live `PlatformDispatcher` /
  `WidgetsBindingObserver` theme & locale snapshots.
- **Threading & `nve pair` constraints**:
  - Sync and async-start host thunks use `NativeCallable.isolateLocal`, so attached Rust apps
    **must** invoke Direct-FFI ops on the owning Flutter UI isolate thread driving `libnve_runtime`
    (invoking an `isolateLocal` callable from another OS thread aborts the Dart VM; `cancel` uses
    `NativeCallable.listener` and is cross-thread safe).
  - `flutter-plugin` supports outbound `DirectEventHub` push events over `nve pair`, but
    intentionally does **not** register `wire_to_direct_*` RPC bridges (remote `PairHostRpcBridge`
    calls dispatch on a background Tokio thread and therefore return `Unsupported`). Do not
    register `wire_to_direct_*` bridges over Dart `isolateLocal` ops tables from elsewhere in the
    same process.
  - Teardown order is enforced mechanically for sessions bound via `registerOnSession` /
    `registerOnController` / `trackSession`: calling `osModules.unregisterAll()` or
    `osModules.dispose()` while a tracked session still has an attached app fails fast with
    `StateError` instead of deadlocking `DirectHostRegistry.unregister_and_wait` on the UI isolate.

## Quickstart

```dart
final controller = NveCanvasController.open(
  app: ffi.DynamicLibrary.open('libnve_example_kitchen_sink.dylib'),
);
final osModules = NveDirectOsModules()..registerOnController(controller);
// ...
NveCanvasView(controller: controller);
// On teardown (owning UI isolate — ALWAYS dispose controllers/sessions BEFORE osModules
// so attached surfaces release DirectHostRegistry leases before unregister_host_ops):
// controller.dispose();
// osModules.dispose();
```

See [example/main.dart](example/main.dart).

## Verification

```bash
cargo build -p nve-runtime -p nve-example-kitchen-sink
(cd hosts/flutter-plugin && flutter analyze && flutter test)
```

`scripts/check-all.sh` also analyzes a widget generated from
[test/fixtures/export_spec.json](test/fixtures/export_spec.json) against the plugin API.
