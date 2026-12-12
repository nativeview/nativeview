//! OS-backed secure credential storage for Native View Engine: Keychain on macOS and iOS,
//! `AndroidKeyStore` AES-256-GCM on Android, Credential Manager on Windows, Freedesktop Secret
//! Service (over GIO GDBus) on Linux, and [`MemorySecureStore`] for headless tests.
//!
//! Full guides—including platform entitlements, `(service, account)` key limits, security scope,
//! and testing recipes—live in [`packages/modules/secure-store/docs/`](https://nativeview.org/docs/modules/secure-store).
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_secure_store::{MemorySecureStore, SecureStoreBackend};
//!
//! let store = MemorySecureStore::new();
//! store.set("com.example.myapp", "refresh_token", b"tok_live_9f8a").unwrap();
//! assert_eq!(
//!     store.get("com.example.myapp", "refresh_token").unwrap().as_deref(),
//!     Some(&b"tok_live_9f8a"[..])
//! );
//! assert!(store.delete("com.example.myapp", "refresh_token").unwrap());
//! ```
//!
//! Enable the `native` feature in host binaries to use `NativeSecureStore`, or bind a platform
//! host over [`DirectSecureStoreClient`] / [`SecureStoreService`].

pub mod spec;
#[cfg(feature = "native")]
pub mod native;
#[cfg(feature = "devtools")]
pub mod devtools;

use std::collections::BTreeMap;
use std::sync::Mutex;

#[cfg(feature = "devtools")]
pub use devtools::{
    register_secure_store_devtools_plugin, secure_store_devtools_plugin, AuditedSecureStore,
    SecureStoreAuditEntry, SecureStoreInspector, SecureStoreOp, TrackedCredential,
    SECURE_STORE_DEVTOOLS_PLUGIN_ID,
};

pub use spec::{
    box_secure_store_host_ops, DirectSecureStoreClient, NvModSecureStoreHostOps,
    SecureStoreBackend, SecureStoreContract, SecureStoreProvider, SecureStoreService,
    NV_MOD_SECURE_STORE_SCHEMA_HASH, NV_MOD_SECURE_STORE_SERVICE_ID,
};
use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_SECURE_STORE};

#[cfg(feature = "native")]
pub use native::NativeSecureStore;

pub const METHOD_GET: u32 = spec::NV_MOD_SECURE_STORE_METHOD_GET;
pub const METHOD_SET: u32 = spec::NV_MOD_SECURE_STORE_METHOD_SET;
pub const METHOD_DELETE: u32 = spec::NV_MOD_SECURE_STORE_METHOD_DELETE;

/// Rejects empty `service` or `account` keys with [`ServiceError::InvalidArg`].
pub fn validate_key(service: &str, account: &str) -> Result<(), ServiceError> {
    if service.is_empty() {
        return Err(ServiceError::InvalidArg(
            "secure store service must not be empty".into(),
        ));
    }
    if account.is_empty() {
        return Err(ServiceError::InvalidArg(
            "secure store account must not be empty".into(),
        ));
    }
    Ok(())
}

/// Secure-store spec contract (`contract = "crate::SecureStoreRules"`): validates `(service, account)`
/// keys and normalizes `NotFound` to `Ok(None)` on `get` and `Ok(false)` on `delete`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecureStoreRules;

impl SecureStoreContract for SecureStoreRules {
    #[inline]
    fn get(
        service: &str,
        account: &str,
        mut next: impl FnMut(&str, &str) -> Result<Option<Vec<u8>>, NvModStatus>,
    ) -> Result<Option<Vec<u8>>, NvModStatus> {
        validate_key(service, account)?;
        match next(service, account) {
            Err(NvModStatus::NotFound) => Ok(None),
            other => other,
        }
    }

    #[inline]
    fn set(
        service: &str,
        account: &str,
        secret: &[u8],
        mut next: impl FnMut(&str, &str, &[u8]) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        validate_key(service, account)?;
        next(service, account, secret)
    }

    #[inline]
    fn delete(
        service: &str,
        account: &str,
        mut next: impl FnMut(&str, &str) -> Result<bool, NvModStatus>,
    ) -> Result<bool, NvModStatus> {
        validate_key(service, account)?;
        match next(service, account) {
            Err(NvModStatus::NotFound) => Ok(false),
            other => other,
        }
    }
}

impl ServiceSlot for SecureStoreService {
    const SLOT: ServiceSlotId = SLOT_SECURE_STORE;
}

/// Deterministic in-memory [`SecureStoreBackend`] for tests and headless environments.
#[derive(Debug, Default)]
pub struct MemorySecureStore {
    secrets: Mutex<BTreeMap<(String, String), Vec<u8>>>,
}

impl MemorySecureStore {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn snapshot_key_sizes(&self) -> Vec<(String, String, usize)> {
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        secrets
            .iter()
            .map(|((svc, acc), val)| (svc.clone(), acc.clone(), val.len()))
            .collect()
    }
}

impl SecureStoreBackend for MemorySecureStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        validate_key(service, account)?;
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        Ok(secrets.get(&(service.to_owned(), account.to_owned())).cloned())
    }

    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NvModStatus> {
        validate_key(service, account)?;
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        secrets.insert((service.to_owned(), account.to_owned()), secret.to_vec());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, NvModStatus> {
        validate_key(service, account)?;
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        Ok(secrets
            .remove(&(service.to_owned(), account.to_owned()))
            .is_some())
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/keys-and-security.mdx")]
    mod keys_and_security {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

