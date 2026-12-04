# `nativeview-app-scene`

Standalone opt-in NV capability module for platform-universal multi-surface lifecycle, process presence (`Standard`, `Accessory`, `Adaptive`), anchored flyouts, modal sheets, Picture-in-Picture, app badges, and display work-area discovery (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).

## Architecture

- **Direct-FFI spec**: `spec/app_scene.nv.rs` defines C-ABI POD structs (`AppSceneCapabilities`, `ScreenRect`, `Size2f`, `DisplayInfo`, `SurfaceBoundsUpdate`), typed lifecycle/bounds/state/display/presence events, and host ops (`NvModAppSceneHostOps` / `DirectAppSceneClient`).
- **Single-source policy**: `src/policy.rs` declares `APP_SCENE_POLICY` via `nativeview_abi::nv_policy!`, rendered into host languages by `nv codegen abi`.
- **Validation & testing**: `src/validate.rs` enforces strict ingress bounds/key/title checks; `src/memory.rs` provides `MemoryAppScene` backed by single-source `nativeview-interop::WindowManager` and `ToggleDebounce`.
