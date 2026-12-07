# `nativeview-storage-web`

Browser `wasm32` leaf for `nativeview-storage` (`packages/modules/storage/web`) implementing [`nativeview_storage::StorageBackend`] over `window.localStorage` via a minimal `wasm_bindgen(inline_js)` bridge with **zero `web-sys` dependency**.

## Key Public API

- `BrowserStorage`: `LocalStorageBackend<BrowserLocalStorageDriver>` on `wasm32`, `LocalStorageBackend<MemoryKeyValueDriver>` on native hosts.
- `LocalStorageBackend<D: KeyValueDriver>`: namespace-scoped, hex-keyed (lexicographically order- and prefix-preserving), base64-framed KV backend with atomic batch rollback on `QuotaExceededError`.
- `MemoryKeyValueDriver`: deterministic host-testable driver with optional byte quota and availability fault injection.

```rust
use nativeview_storage::StorageBackend;
use nativeview_storage_web::BrowserStorage;

let storage = BrowserStorage::new();
storage.open("app").unwrap();
storage.put("app", b"theme", b"dark").unwrap();
assert_eq!(storage.get("app", b"theme").unwrap().as_deref(), Some(b"dark".as_slice()));
```

## Verification

```bash
cargo test -p nativeview-storage-web
cargo check -p nativeview-storage-web --target wasm32-unknown-unknown
```
