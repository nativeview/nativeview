# `nativeview-example-video-showcase`

Standalone pure-spec Desktop Skia and Web/WASM interactive showcase for [`nativeview-video`](../README.md).

## What It Exercises

- **Direct-FFI control plane (`DirectVideoClient`, `0x001C`)**:
  - `capabilities`, `create_session`, `set_source` (safe `https://` + blocked `javascript:` / `data:` surfacing exact `InvalidArg`),
  - `play`, `pause`, `seek_ms`, `set_volume`, `set_muted`, `set_looping`, `set_playback_rate` (including invalid `0.0` / `-1.0` -> `InvalidArg`), `playback_state` 48-byte POD snapshot readout, and `close_session`.
- **Declarative `nv.video_player` (`VideoPlayer`) table**:
  - Live `table_effect` mutations of `session_id`, `fit` (`VideoResizeMode`), `controls`, and SSR-bootstrap `initial_src`, rendered as `<video playsinline>` on Web via `install_video_web` (`VideoWebSystem`).
- **Push events (`use_direct_event`)**:
  - Live `ready`, `state_changed`, `progress`, `ended`, and `error` decoding through `VideoEvent::read_direct`.

## Running Locally

```bash
# Desktop Skia interactive window (pure-spec MemoryVideo over Direct-FFI)
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml

# Headless CPU-Skia smoke check / PNG screenshot
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml -- --headless-smoke
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml -- --screenshot /tmp/video-showcase.png

# Native unit, headless SSR, and CPU-Skia tests
CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/video/example/Cargo.toml

# Browser Web/WASM build & live headless-Chrome E2E tests
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/video/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
wasm-pack build packages/modules/video/example --target web --out-dir web/pkg -- --features web
```
