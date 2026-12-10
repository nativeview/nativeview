<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-storage`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/storage) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/storage)

Embedded crash-safe binary key-value store for persistent application state, offline caches,
and structured local records. Each namespace uses an append-only write-ahead log (WAL) with
per-record checksums, torn-tail recovery, atomic batches, ordered prefix scans, and on-demand
compaction. For credentials or secrets, use `nativeview-secure-store` instead.

## Quickstart

```rust
use nativeview_storage::{KvStore, StorageError};

fn main() -> Result<(), StorageError> {
    let mut store = KvStore::in_memory();
    store.put(b"settings:theme", b"dark")?;
    assert_eq!(store.get(b"settings:theme")?.as_deref(), Some(b"dark".as_slice()));
    Ok(())
}
```

For multi-namespace persistence on disk, use `NativeStorage::with_root_dir` via
`StorageBackend`; for headless tests, use `MemoryStorage`.

## Platforms

- **iOS, macOS, Android, Windows, Linux:** `NativeStorage` / `KvStore` (`.nv-wal` on disk)
- **Web (WASM):** `nativeview-storage-web` (`BrowserStorage` over `window.localStorage`)
- **Apple / Android / C++20 / Dart & Flutter:** Native and Direct-FFI host bindings in `packages/modules/storage/`
- **Tests:** `MemoryStorage` / `KvStore::in_memory`

## Guides

See the [Storage module guides](https://nativeview.org/docs/modules/storage) for setup,
cross-platform backend selection, atomic batches, prefix scans, compaction, and host bindings.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
