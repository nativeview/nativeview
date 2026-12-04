# `nativeview-storage`

Standalone opt-in pure-Rust crash-safe WAL binary key-value / record store library (`packages/modules/storage`, **Capability Module layer**) with atomic `NV_STORAGE_WAL` persistence, torn-tail recovery, and compaction.

## Key Public API

- `KvStore` (`KvStore::open(path)`, `KvStore::in_memory()`), `KvStoreManager`
- `StorageBackend`, `NativeStorage`, `MemoryStorage`
- `StorageWriteOp`, `StorageEntry`, `StorageOpenInfo`, `CompactStats`, `StorageError`

```rust
use nativeview_storage::{KvStore, MemoryStorage, StorageBackend};

let mut kv = KvStore::in_memory();
kv.put(b"greeting", b"hello").unwrap();
assert_eq!(kv.get(b"greeting").unwrap().as_deref(), Some(b"hello".as_slice()));

let storage = MemoryStorage::new();
storage.open("default").unwrap();
storage.put("default", b"k", b"v").unwrap();
```

## Dependency Invariants

- **Depends ONLY on**: `nativeview-codec`, `nativeview-hash`.
- **Must NOT depend on**: `nativeview-engine`, `nativeview-store`, `nativeview-host-services`, `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-storage
```
