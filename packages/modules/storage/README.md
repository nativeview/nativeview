<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-storage`

[![crates.io](https://img.shields.io/crates/v/nativeview-storage.svg)](https://crates.io/crates/nativeview-storage)
[![docs.rs](https://docs.rs/nativeview-storage/badge.svg)](https://docs.rs/nativeview-storage)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/storage) · [API Reference](https://docs.rs/nativeview-storage) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/storage)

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

For multi-namespace persistence on disk, use [`NativeStorage::with_root_dir`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=NativeStorage%3A%3Awith_root_dir) via
[`StorageBackend`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=StorageBackend); for headless tests, use [`MemoryStorage`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=MemoryStorage).

## Platforms

- **iOS, macOS, Android, Windows, Linux:** [`NativeStorage`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=NativeStorage) / [`KvStore`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=KvStore) (`.nv-wal` on disk)
- **Web (WASM):** `nativeview-storage-web` (`BrowserStorage` over `window.localStorage`)
- **Apple / Android / C++20 / Dart & Flutter:** Native and Direct-FFI host bindings in `packages/modules/storage/`
- **Tests:** [`MemoryStorage`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=MemoryStorage) / [`KvStore::in_memory`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=KvStore%3A%3Ain_memory)

## Guides

See the [Storage module guides](https://nativeview.org/docs/modules/storage) for setup,
cross-platform backend selection, atomic batches, prefix scans, compaction, and host bindings.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
