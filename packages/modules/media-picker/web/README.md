# `nativeview-media-picker-web`

Web leaf of `nativeview-media-picker` (Zero-permission native photo/video picker, embedded inline picker view, and system camera capture).

## Key Public API

- `MediaPickerWebSystem`: the `WebTableSystem` of the `nv.media_picker` table.
- `register(&mut WebTableRegistry)`: installs it on a renderer's table registry.

## Dependency Invariants

- Depends only on `nativeview-backend-web`, `nativeview-media-picker` and `nativeview-store`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-media-picker-web
```
