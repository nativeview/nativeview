<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-camera-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-camera-web.svg)](https://crates.io/crates/nativeview-camera-web)
[![docs.rs](https://docs.rs/nativeview-camera-web/badge.svg)](https://docs.rs/nativeview-camera-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-camera-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/camera/web)

Browser leaf of `nativeview-camera` (`NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `nv.camera.preview`):
the generated `export_camera_web_host!` binding (ADR-018) over `js/host.js` (+ `session.js`,
`capture.js`, `controls.js`, `previews.js`), whose `getUserMedia` sessions, `ImageCapture` /
canvas stills, `MediaRecorder` recordings, `applyConstraints` controls and preview binding
implement `CameraProvider`; and the
[`CameraWebSystem`](https://docs.rs/nativeview-camera-web/latest/nativeview_camera_web/?search=CameraWebSystem) DOM / SSR adapter of `CameraPreviewTable`.

[`WebCamera`](https://docs.rs/nativeview-camera-web/latest/nativeview_camera_web/?search=WebCamera) is `WebCameraHost` on `wasm32` and the shared in-memory
[`nativeview_camera::MemoryCameraBackend`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=MemoryCameraBackend) elsewhere (native tests of web hosts): hosts create it
with [`web_camera`](https://docs.rs/nativeview-camera-web/latest/nativeview_camera_web/?search=web_camera), box it with [`web_camera_host_ops`](https://docs.rs/nativeview-camera-web/latest/nativeview_camera_web/?search=web_camera_host_ops) and route its events with
[`subscribe_web_camera`](https://docs.rs/nativeview-camera-web/latest/nativeview_camera_web/?search=subscribe_web_camera).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
