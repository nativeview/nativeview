<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-storage`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/storage) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/storage)

Embedded crash-safe binary key-value store for persistent application state, offline caches,
and structured local records.

Each namespace is persisted in an append-only write-ahead log (WAL) with per-record checksums,
automatic torn-tail recovery on reopen, atomic multi-key write batches, lexicographical prefix
scans, and explicit log compaction. For credentials, tokens, or secrets, use
`nativeview-secure-store` instead.

## Quickstart

```rust
use nativeview_storage::{KvStore, StorageWriteOp};

let mut store = KvStore::in_memory();
store.put(b"settings:theme", b"dark")?;
assert_eq!(store.get(b"settings:theme")?.as_deref(), Some(b"dark".as_slice()));

store.commit_batch(&[
    StorageWriteOp::Put {
        key: b"user:01".to_vec(),
        value: b"alice".to_vec(),
    },
    StorageWriteOp::Put {
        key: b"user:02".to_vec(),
        value: b"bob".to_vec(),
    },
])?;

let users = store.scan_prefix(b"user:", 10);
assert_eq!(users.len(), 2);
```

For thread-safe multi-namespace persistence on disk, use `NativeStorage::with_root_dir`
through the `StorageBackend` trait; for parallel headless tests, swap in `MemoryStorage`.

## Supported Platforms

| Platform | Backend |
| :--- | :--- |
| **iOS, macOS, Android, Windows, Linux** | `NativeStorage` / `KvStore` (append-only `.nv-wal` on disk) |
| **Web (WASM)** | `nativeview-storage-web` (`BrowserStorage` over `window.localStorage`) |
| **Apple / Android / C++20 / Dart & Flutter** | Host bindings under `packages/modules/storage/` |
| **Headless / Tests** | `MemoryStorage` / `KvStore::in_memory` |

## Documentation

Full guides covering namespaces, limits, atomic batches, prefix scans, compaction, and platform
behavior live in [`packages/modules/storage/docs/`](https://nativeview.org/docs/modules/storage).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
