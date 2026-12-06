# `nativeview-camera-web`

Browser leaf of `nativeview-camera` (`NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `nv.camera.preview`).

## Role & API

- `WebCamera`: the generated `export_camera_web_host!` binding (`WebCameraHost`, ADR-018) over the `// @ts-check` browser host `js/host.js` (`createCameraHost`) on `wasm32`; the shared `MemoryCameraBackend` elsewhere. Hosts create it with `web_camera` (the JS host is ensured eagerly: its listeners must run from the start), box it with `web_camera_host_ops` and route a surface's events with `subscribe_web_camera` (RAII).
- `js/`: `host.js` (sessions per owning surface, permissions, devices, events, `devicechange` / `visibilitychange` / `pagehide`), `session.js` (format presets, `getUserMedia` targets, open / reconfigure / teardown), `capture.js` (`ImageCapture` + canvas stills, `MediaRecorder`), `controls.js` (`applyConstraints` controls, zoom ramp), `previews.js` (preview stream binding).
- `CameraRules` (declared on the spec as `contract = "crate::CameraRules"`): the shared Rust contract (finite / in-range controls, photo quality, photo bound) and camera policy (zoom-ramp rate bounds, default snapshot quality) wrapping every platform leaf.
- `CameraWebSystem`: `WebTableSystem` for `CameraPreviewTable` rendering `<video autoplay playsinline muted>` with `object-fit` / `always` mirror CSS; on connect or row change it dispatches `PREVIEW_EVENT` on the element, and the host binds the session's `MediaStream` (and mirrors `auto` previews of front cameras).
- `revoke_object_url`: releases a photo / recording `blob:` URL early.

## Verification

```bash
cargo test --locked -p nativeview-camera-web
cargo check --locked --target wasm32-unknown-unknown -p nativeview-camera-web
cargo test --locked -p nativeview-codegen --test web_host_js_typecheck
NV_E2E_ONLY=camera node hosts/web-shell/e2e/run.mjs --rebuild --dev
```
