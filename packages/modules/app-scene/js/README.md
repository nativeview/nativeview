# `@nativeview/app-scene`

Browser side of the NativeView App Scene module (`0x001A`, `impl = "host"`), generated from
`packages/modules/app-scene/src/spec.rs` and backed by `@nativeview/host`:

- **Types** (`.`, `./web`): `HybridAppSceneHost` and `CreateAppSceneHost`, the contract a browser
  host implements for the Rust `export_app_scene_web_host!` binding (ADR-018).
- **Implementation** (`./host`, also re-exported from `./web`): `createAppSceneHost`, the checked
  browser realization (`window.open`, Document PiP, DOM `[popover]`, extension popup document,
  badges, `window.screen`). The surface state machine runs in the Rust `WebAppScene`, which only
  forwards realization calls; `toggleSurface`, `reanchorFlyout` and `respondCloseRequest` throw
  `Unsupported`.
