# `nativeview_flutter` — Native View Engine Backend for Flutter

Runs an NV app on `libnv_runtime` and renders it on Flutter's own `Canvas` (zero PlatformViews)
through `package:nativeview_host` (`packages/core/host-dart`).

```
Flutter widget tree
  ├── NvCanvasView        RenderBox: layout at its size, paint, input, semantics
  │     └── NvCanvasController ──► RuntimeSession (dart:ffi) ──► libnv_runtime
  │                                    ├── attached app (nv_get_interface)
  │                                    ├── live pairing (nv://pair)
  │                                    └── NV02 replay
  └── NvPairedSurface     pairing controls + NvCanvasView
```

- **Painting** reads the published scene tables directly (`NvScenePainter`): fills, borders,
  radius, opacity, visibility, overflow clip, `z_index`, transforms, inherited typography, text,
  and scroll shifts. Module tables dispatch in O(1) through 128-slot dense `NvTablePainter` /
  `NvTableLayerPainter` registries (with `NvCanvasTablePainter`, `NvSvgTablePainter`,
  and `NvImageTablePainter` living in
  `packages/modules/{canvas,svg,image,text-input}/flutter` and registered by
  `packages/packs/standard-flutter`).
- **Input**: pointer down/move/up and press go to the runtime's hit-test target; wheel and drag
  (past touch slop) scroll the deepest scroll container via `scroll_by`.
- **Semantics**: `Accessibility` roles/states/labels, text, and press targets, with taps routed
  back as presses (module painters emit their own semantics).
- **Commands** (`NvCanvasController.sendCommand`) are root `Custom` events.

- **Runtime hooks**: `setProps` forwards host props (`set_props`), `onAppEvent` receives events
  the app emitted (`drain_emitted_events`, drained after every tick), and module painters resolve
  flat resources through `resources` (`resource_payload`, borrowed per scene read).
- **Module-free backend**: `packages/backends/flutter` carries zero `packages/modules/*`
  dependencies. For Direct-FFI OS modules (`NvDirectOsModules`, Flutter SDK adapters, and the
  optional `libnv_os_modules` C-ABI loader), depend on `packages/packs/standard-flutter`
  (`package:nativeview_standard_flutter`).

## Quickstart

```dart
final controller = NvCanvasController.open(
  app: ffi.DynamicLibrary.open('libnativeview_example_kitchen_sink.dylib'),
);
// ...
NvCanvasView(controller: controller);
// On teardown:
// controller.dispose();
```

See [example/main.dart](example/main.dart).

## Verification

```bash
cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures
(cd packages/backends/flutter && flutter analyze --fatal-infos && flutter test)
```

`scripts/check-all.sh` also analyzes a widget generated from
[test/fixtures/export_spec.rs](test/fixtures/export_spec.rs) against the backend API.
