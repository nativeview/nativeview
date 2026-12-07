# NativeView TV Showcase (`packages/modules/tv/example`)

Standalone pure-spec Desktop Skia showcase for `nativeview-tv` (`SpatialFocusEngine`, per-group LRU focus memory, modal focus trap, `TvOverscanInsets`, `map_web_tv_key`, and `GamepadRepeater`).

## Run

```bash
cargo run --manifest-path packages/modules/tv/example/Cargo.toml
cargo run --manifest-path packages/modules/tv/example/Cargo.toml -- --headless-smoke
cargo test --manifest-path packages/modules/tv/example/Cargo.toml
```
