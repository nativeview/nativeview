# `nativeview-filesystem` Standalone Showcase

Interactive pure-spec Desktop Skia showcase exercising `DirectFilesystemClient`
(`NV_MOD_FILESYSTEM_SERVICE_ID = 0x0011`), `StandardPathKind` resolution, async
`pick_files` / `save_file` dialogs, and `MemoryFilesystem` over Direct-FFI.

## Run

```bash
# Headless CPU-Skia smoke verification
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml -- --headless-smoke

# Render a PNG screenshot
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml -- --screenshot /tmp/filesystem.png

# Launch interactive desktop Skia window
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml
```

## Test

```bash
cargo test --manifest-path packages/modules/filesystem/example/Cargo.toml
```
