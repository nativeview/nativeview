<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-filesystem`

[![crates.io](https://img.shields.io/crates/v/nativeview-filesystem.svg)](https://crates.io/crates/nativeview-filesystem)
[![docs.rs](https://docs.rs/nativeview-filesystem/badge.svg)](https://docs.rs/nativeview-filesystem)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/filesystem) · [API Reference](https://docs.rs/nativeview-filesystem) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/filesystem)

Cross-platform standard OS directories, asynchronous native file/folder pickers, and sandboxed
`nv-path://` asset loading for **Native View Engine**.

## Capabilities

- **Standard OS directories** ([`StandardPathKind`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=StandardPathKind)): Resolve `Data`, `Cache`, `Config`,
  `Temp`, `Documents`, and `Downloads` across macOS, iOS, Android, Windows, and Linux.
- **Asynchronous native pickers**: Open single files, multiple files, folders (`pick_files`
  with [`FilePickerOptions`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=FilePickerOptions) and [`FileFilter`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=FileFilter)), and save dialogs (`save_file` with
  [`SaveFileOptions`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=SaveFileOptions)) without blocking the UI thread.
- **Sandboxed `nv-path://` assets**: Serve app-scoped files under `<OS dir>/<app_dir>/<rel>`
  via [`StandardPathAssetSource`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=StandardPathAssetSource) and [`register_standard_path_assets`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=register_standard_path_assets) with traversal,
  symlink-escape, regular-file, and byte-size guards.
- **Headless testing**: Use [`MemoryFilesystem`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=MemoryFilesystem) for deterministic tests with no OS dialogs or
  disk side effects.

## Quick Start

```rust
use std::sync::{Arc, Mutex};
use nativeview_filesystem::{
    FileFilter, FilePickerOptions, FilesystemAsyncBackend, FilesystemBackend,
    MemoryFilesystem, StandardPathKind,
};

let fs = MemoryFilesystem::new();
let docs = fs.standard_path(StandardPathKind::Documents).unwrap();
assert_eq!(docs, "/mem/documents");

let picked = Arc::new(Mutex::new(Vec::new()));
let picked_out = Arc::clone(&picked);
fs.pick_files(
    FilePickerOptions {
        title: Some("Open Document".into()),
        initial_dir: Some(docs),
        filters: vec![FileFilter::new("Documents", ["txt", "md"])],
        allow_multiple: false,
        pick_directories: false,
    },
    Box::new(move |res| {
        if let Ok(paths) = res {
            *picked_out.lock().unwrap() = paths;
        }
    }),
);
assert_eq!(*picked.lock().unwrap(), vec!["/mem/documents/sample.txt"]);
```

## Features

- `spec` *(default)*: Client types, traits, [`MemoryFilesystem`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=MemoryFilesystem), and
  [`StandardPathAssetSource`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=StandardPathAssetSource). Links no OS frameworks — keep this default for app dynamic
  libraries.
- `native` *(opt-in)*: Compiles and links the per-OS C/Objective-C core (AppKit/UIKit,
  Win32/COM, Linux GIO XDG Portal) and enables `NativeFilesystem` and `native_standard_path`.
  Enable only in host binaries or OS integration tests.

## Documentation & Example

- Full module guides: [Filesystem Docs](https://nativeview.org/docs/modules/filesystem)
  (colocated in `packages/modules/filesystem/docs/`)
- Runnable demo app: `packages/modules/filesystem/example/`

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
