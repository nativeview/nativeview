# `nve-camera-web`

Thin Web (`nve-backend-web`) leaf adapter for `nve-camera` rendering slim `CameraPreviewTable` `<video>` elements (`data-nve-camera-session`, `data-nve-camera-fit`, `data-nve-camera-mirror`, `data-nve-camera-orientation`) via `WebTableRegistry`.

## Role & API

- Exports `CameraWebSystem` implementing `WebTableSystem` for `CameraPreviewTable`.

## Invariants

- Leaf backend adapter only; keeps camera/WebRTC glue completely out of `nve-backend-web` for minimal apps.
- Supports both SSR markup and live WASM DOM attachment.

## Verification

```bash
cargo test -p nve-camera-web
```
