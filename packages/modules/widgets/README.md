# `nativeview-widgets`

Pure-spec, Dioxus-free core crate for NV cross-platform widgets (`packages/modules/widgets`):

- **App-side Direct-FFI (`src/spec.rs`, `interface_id = 0x001D`)**: `WidgetsHost` for reloading timelines, enumerating active widgets, discovering the OS shared container directory, and managing ActivityKit Live Activities (`state_bytes <= 2,400 B`).
- **Stateless Provider & Scoped Batch Scene C ABI (`include/nv_widgets_scene.h`, `src/ffi.rs`)**: 10 thread-safe functions publishing standard `NvSceneView` frames readable by `SceneReader` across Rust, C++, Swift, and Java.
- **Tables & Canonical Resource (`src/tables.rs`)**: `WidgetStyle` (`nv.widget.style`, 1 word), `WidgetAction` (`nv.widget.action`, 8 words), and length-prefixed canonical `WidgetActionPayload` (`FlatResource`).
- **Zero-Taffy `WidgetScenePublisher` (`src/publisher.rs`)**: exhaustive `SceneFact::ALL` publication, non-destructive `nv.toggle` pruning before `MAX_DEPTH = 8` / `MAX_NODES = 64` caps, `MAX_SVG_OP_BYTES = 2048`, and inline raster rejection.
- **Explicit `WidgetActionRouter` & Crash-Safe HLC Outbox (`src/router.rs`, `src/store.rs`)**: sorted-slice `u64` dispatch (zero static-init registration), monotonic HLC `OpId`, `NV_OP001` checksummed outbox envelopes, pending-op TTL + `RollbackOp`, and iOS `CLASS_C` pre-write file protection.

## Runnable Cross-Platform Example App (`example/`)

Anyone testing `packages/modules/widgets` can build and run the colocated example app in [`example/`](example/README.md) across iOS Simulator (`.app` + WidgetKit `.appex`), Android Emulator (zero-AndroidX APK), and Windows 11 (Adaptive Cards 1.5 + MSIX `IWidgetProvider`):

```bash
./packages/modules/widgets/example/ios/build-simulator.sh
./packages/modules/widgets/example/android/build-apk.sh
pwsh -File packages/modules/widgets/example/windows/build-windows.ps1
```

## Verification

```bash
cargo test -p nativeview-widgets -p nativeview-widgets-macros
cargo clippy -p nativeview-widgets -p nativeview-widgets-macros --all-targets -- -D warnings
```
