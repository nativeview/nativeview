<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-secure-store`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/secure-store) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/secure-store)

OS-backed secure credential storage for Native View Engine: Keychain on macOS and iOS,
`AndroidKeyStore` AES-256-GCM on Android, Credential Manager on Windows, Freedesktop Secret
Service (over GIO GDBus) on Linux, and `MemorySecureStore` for headless tests.

Full guides—including platform entitlements, `(service, account)` key limits, security scope,
and testing recipes—live in [`packages/modules/secure-store/docs/`](https://nativeview.org/docs/modules/secure-store).

## Quickstart

```rust
use nativeview_secure_store::{MemorySecureStore, SecureStoreBackend};

let store = MemorySecureStore::new();
store.set("com.example.myapp", "refresh_token", b"tok_live_9f8a").unwrap();
assert_eq!(
    store.get("com.example.myapp", "refresh_token").unwrap().as_deref(),
    Some(&b"tok_live_9f8a"[..])
);
assert!(store.delete("com.example.myapp", "refresh_token").unwrap());
```

Enable the `native` feature in host binaries to use `NativeSecureStore`, or bind a platform
host over `DirectSecureStoreClient` / `SecureStoreService`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
