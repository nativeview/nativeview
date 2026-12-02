# `nve-video`

Pure-spec capability crate defining the Direct-FFI video playback control plane (`0x001C`, `SLOT_VIDEO = 11`, `surface_scoped = true`), the slim SSR-bootstrap `VideoPlayer` (`nve.video_player`) presentation table (0 commands, 0 table events), single-source URI validation policy, and deterministic `MemoryVideo` backend.

## Role & API

- Direct-FFI control plane (`spec/video.nve.rs`, `DirectVideoClient`, `NveModVideoHostOps`, `VideoBackend`, `MemoryVideo`) for synchronous session lifecycle, playback controls, zero-alloc POD `seek_ms` / `playback_state`, and `owner_surface`-targeted push events (`ready`, `state_changed`, `progress`, `ended`, `error`).
- `VideoPlayer` (`#[derive(NveTable)]`) with `session_id`, `fit` (`VideoResizeMode`), `controls`, `poster_uri`, and SSR-bootstrap `initial_src`.
- Platform adapters live in sibling subdirectories (`web/`, `skia/`, `apple/`).

## Verification

```bash
cargo test -p nve-video
```
