//! Secure credential store capability (`NVE_MOD_SECURE_STORE_SERVICE_ID`) backed by
//! `spec/secure_store.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_SECURE_STORE`), wire-free Direct-First C-ABI ops ([`NveModSecureStoreHostOps`] /
//! [`DirectSecureStoreClient`]), deterministic [`MemorySecureStore`], and OS Keychain / Credential
//! Manager [`NativeSecureStore`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/secure_store_hybrid.generated.rs"));
}
pub mod native;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use generated::{
    box_secure_store_host_ops, DirectSecureStoreClient, NveModSecureStoreHostOps,
    NVE_MOD_SECURE_STORE_SCHEMA_HASH, NVE_MOD_SECURE_STORE_SERVICE_ID,
};
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_SECURE_STORE};

pub use native::NativeSecureStore;

pub const METHOD_GET: u32 = generated::NVE_MOD_SECURE_STORE_METHOD_GET;
pub const METHOD_SET: u32 = generated::NVE_MOD_SECURE_STORE_METHOD_SET;
pub const METHOD_DELETE: u32 = generated::NVE_MOD_SECURE_STORE_METHOD_DELETE;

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

/// Direct typed in-process backend for OS Keychain / Credential Manager storage.
pub trait SecureStoreBackend: Send + Sync {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError>;
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError>;
    fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError>;
}

impl ServiceSlot for dyn SecureStoreBackend {
    const SLOT: ServiceSlotId = SLOT_SECURE_STORE;
}

#[inline]
fn normalize_get_result(res: Result<Option<Vec<u8>>, ServiceError>) -> Result<Option<Vec<u8>>, ServiceError> {
    match res {
        Ok(secret) => Ok(secret),
        Err(ServiceError::NotFound) => Ok(None),
        Err(err) => Err(err),
    }
}

#[inline]
fn normalize_delete_result(res: Result<bool, ServiceError>) -> Result<bool, ServiceError> {
    match res {
        Ok(deleted) => Ok(deleted),
        Err(ServiceError::NotFound) => Ok(false),
        Err(err) => Err(err),
    }
}

struct OwnedBackendAdapter<B: SecureStoreBackend + ?Sized>(Arc<B>);

impl<B: SecureStoreBackend + ?Sized> generated::SecureStoreBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        normalize_get_result(self.0.get(service, account)).map_err(NveModStatus::from)
    }

    #[inline]
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        self.0
            .set(service, account, secret)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn delete(&self, service: &str, account: &str) -> Result<bool, NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        normalize_delete_result(self.0.delete(service, account)).map_err(NveModStatus::from)
    }
}

/// Boxes any [`SecureStoreBackend`] into a Direct-First C-ABI [`NveModSecureStoreHostOps`] table.
pub fn box_secure_store_backend_host_ops<B: SecureStoreBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModSecureStoreHostOps> {
    box_secure_store_host_ops(Arc::new(OwnedBackendAdapter(backend)))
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
}

impl SecureStoreBackend for MemorySecureStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        validate_key(service, account)?;
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        Ok(secrets.get(&(service.to_owned(), account.to_owned())).cloned())
    }

    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
        validate_key(service, account)?;
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        secrets.insert((service.to_owned(), account.to_owned()), secret.to_vec());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError> {
        validate_key(service, account)?;
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
        Ok(secrets
            .remove(&(service.to_owned(), account.to_owned()))
            .is_some())
    }
}

