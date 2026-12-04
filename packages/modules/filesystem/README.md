# `nativeview-filesystem`

Standalone opt-in file picker and standard OS paths capability module (`packages/modules/filesystem`, **Capability Module layer**) with `MemoryFilesystem`, OS `NativeFilesystem`, and async Direct-FFI file pickers.

## Key Public API

- `NV_MOD_FILESYSTEM_SERVICE_ID`, `StandardPathKind`, `FileFilter`, `FilePickerOptions`, `SaveFileOptions`
- `NativeFilesystem`, `native_standard_path`, `MemoryFilesystem`, `FilesystemBackend`, `FilesystemAsyncBackend`
- `METHOD_STANDARD_PATH`, `METHOD_PICK_FILES`, `METHOD_SAVE_FILE`, `DirectFilesystemClient`, `NvModFilesystemHostOps`, `box_filesystem_host_ops`, `box_filesystem_backend_host_ops`

```rust
use nativeview_filesystem::{FileFilter, FilePickerOptions};

let opts = FilePickerOptions {
    allow_multiple: true,
    filters: vec![FileFilter::new("Images", ["png"])],
    ..Default::default()
};
assert!(opts.allow_multiple);
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-filesystem
```
