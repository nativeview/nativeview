<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-secure-store`

[![crates.io](https://img.shields.io/crates/v/nativeview-secure-store.svg)](https://crates.io/crates/nativeview-secure-store)
[![docs.rs](https://docs.rs/nativeview-secure-store/badge.svg)](https://docs.rs/nativeview-secure-store)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/secure-store) · [API Reference](https://docs.rs/nativeview-secure-store) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/secure-store)

OS-backed secure credential storage for Native View Engine: Keychain on macOS and iOS,
`AndroidKeyStore` AES-256-GCM on Android, Credential Manager on Windows, Freedesktop Secret
Service (over GIO GDBus) on Linux, and [`MemorySecureStore`](https://docs.rs/nativeview-secure-store/latest/nativeview_secure_store/?search=MemorySecureStore) for headless tests.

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
host over [`DirectSecureStoreClient`](https://docs.rs/nativeview-secure-store/latest/nativeview_secure_store/?search=DirectSecureStoreClient) / [`SecureStoreService`](https://docs.rs/nativeview-secure-store/latest/nativeview_secure_store/?search=SecureStoreService).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
