# `nativeview-secure-store`

Standalone opt-in secure credential store capability module (`packages/modules/secure-store`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and OS keychain adapters.

## Key Public API

- `NV_MOD_SECURE_STORE_SERVICE_ID`, `SecureStoreBackend`, `MemorySecureStore`, `NativeSecureStore`
- `METHOD_GET`, `METHOD_SET`, `METHOD_DELETE`
- `DirectSecureStoreClient`, `NvModSecureStoreHostOps`, `box_secure_store_host_ops`, `box_secure_store_backend_host_ops`

```rust
use nativeview_secure_store::{MemorySecureStore, SecureStoreBackend};

let store = MemorySecureStore::new();
store.set("app", "token", b"secret").unwrap();
assert_eq!(store.get("app", "token").unwrap().as_deref(), Some(&b"secret"[..]));
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-secure-store
```
