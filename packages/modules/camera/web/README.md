# `nativeview-camera-web`

Browser `wasm32` leaf provider (`WebCamera`) and `WebTableSystem` DOM/SSR adapter (`CameraWebSystem`) for `nativeview-camera` (`NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `nv.camera.preview`).

## Role & API

- `WebCamera`: `Send + Sync` browser `MediaDevices` backend implementing `CameraBackend`, `generated::CameraBackend`, and `generated::CameraAsyncBackend` (`getUserMedia`, `enumerateDevices`, `applyConstraints`, `ImageCapture` + canvas photo capture, `MediaRecorder` codec probing, `MediaStreamTrackProcessor` / `requestVideoFrameCallback` frame pipeline, and `visibilitychange` / `pagehide` track cleanup).
- `CameraWebSystem`: `WebTableSystem` plugin for `CameraPreviewTable` rendering `<video autoplay playsinline muted>` with declarative `object-fit` and horizontal mirror transforms, binding `srcObject` in Step 6 (`sync_connected`) and detaching cleanly on unmount/reset.

## Invariants

- Leaf backend adapter only; keeps browser camera glue completely out of `nativeview-backend-web`.
- All `!Send` JS closures and `MediaStream` handles stay inside `thread_local!` `ReentrantSlotSlab`s (zero `unsafe impl Send`, zero closure or track leaks).

## Verification

```bash
cargo test --locked -p nativeview-camera-web
cargo check --locked --target wasm32-unknown-unknown -p nativeview-camera-web
NV_E2E_ONLY=camera node hosts/web-shell/e2e/run_e2e.mjs --rebuild --dev
```
