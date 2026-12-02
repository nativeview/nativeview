# `nve-app-scene`

Standalone opt-in NVE capability module for platform-universal multi-surface lifecycle, process presence (`Standard`, `Accessory`, `Adaptive`), anchored flyouts, modal sheets, Picture-in-Picture, app badges, and display work-area discovery (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).

## Architecture

- **Direct-FFI spec**: `spec/app_scene.nve.rs` defines C-ABI POD structs (`AppSceneCapabilities`, `ScreenRect`, `Size2f`, `DisplayInfo`, `SurfaceBoundsUpdate`), typed lifecycle/bounds/state/display/presence events, and host ops (`NveModAppSceneHostOps` / `DirectAppSceneClient`).
- **Single-source policy**: `src/policy.rs` declares `APP_SCENE_POLICY` via `nve_abi::nve_policy!`, rendered into host languages by `nve codegen abi`.
- **Validation & testing**: `src/validate.rs` enforces strict ingress bounds/key/title checks; `src/memory.rs` provides `MemoryAppScene` backed by single-source `nve-interop::WindowManager` and `ToggleDebounce`.
