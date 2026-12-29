//! Stateful Direct-First [`VaultHybrid`](crate::spec::VaultHybrid) implementation keeping
//! zeroized [`MasterKey`]s behind opaque [`MasterKeyHandle`] / [`VaultHandle`] IDs and running
//! CPU-heavy Argon2id portable operations off the UI thread with cooperative cancellation.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use nativeview_abi::{HandleTable, NvModStatus, SurfaceToken};
use nativeview_secure_store::DirectSecureStoreClient;
#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

use crate::spec::{
    KdfParams as WireKdfParams, KdfPreset, MasterKeyHandle, VaultHandle, VaultHybrid,
};
use crate::{
    open_portable, open_with_key, seal_portable, seal_with_key, KdfParams, KeychainVault,
    MasterKey, VaultError,
};

#[inline]
const fn map_vault_error(err: &VaultError) -> NvModStatus {
    match err {
        VaultError::InvalidKey(_)
        | VaultError::InvalidRecoveryKey(_)
        | VaultError::InvalidPassphrase(_) => NvModStatus::InvalidArg,
        VaultError::InvalidEnvelope(_) => NvModStatus::Codec,
        VaultError::AuthenticationFailed => NvModStatus::PermissionDenied,
        VaultError::SecureStore(_) | VaultError::Io(_) => NvModStatus::IoError,
        VaultError::Randomness(_) | VaultError::KdfFailed(_) => NvModStatus::InternalError,
    }
}

#[inline]
const fn preset_to_params(preset: KdfPreset) -> KdfParams {
    match preset {
        KdfPreset::Standard => KdfParams::standard(),
        KdfPreset::Interactive => KdfParams::interactive(),
        KdfPreset::FastForTests => KdfParams::fast_for_tests(),
    }
}

enum PortableOp<'a> {
    Seal {
        preset: KdfPreset,
        plaintext: &'a [u8],
    },
    Open {
        bundle: &'a [u8],
    },
}

/// Thread-safe Direct-FFI engine owning zeroized [`MasterKey`] and [`KeychainVault`] handles and
/// tracking in-flight off-UI Argon2id operations for cooperative cancellation.
pub struct DirectVaultEngine {
    keys: HandleTable<MasterKey>,
    vaults: HandleTable<Mutex<KeychainVault<DirectSecureStoreClient>>>,
    inflight: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

impl std::fmt::Debug for DirectVaultEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectVaultEngine")
            .field("live_keys", &self.live_key_count())
            .field("live_vaults", &self.live_vault_count())
            .finish()
    }
}

impl Default for DirectVaultEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectVaultEngine {
    /// Creates an empty [`DirectVaultEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            keys: HandleTable::new(),
            vaults: HandleTable::new(),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns the number of live [`MasterKeyHandle`] entries.
    #[must_use]
    pub fn live_key_count(&self) -> usize {
        self.keys.len()
    }

    /// Returns the number of live [`VaultHandle`] entries.
    #[must_use]
    pub fn live_vault_count(&self) -> usize {
        self.vaults.len()
    }

    fn insert_key(&self, key: Result<MasterKey, VaultError>) -> Result<MasterKeyHandle, NvModStatus> {
        let key = key.map_err(|e| map_vault_error(&e))?;
        Ok(MasterKeyHandle(self.keys.insert(key)))
    }

    fn generate_key_impl(&self) -> Result<MasterKeyHandle, NvModStatus> {
        self.insert_key(MasterKey::generate())
    }

    fn import_recovery_key_impl(&self, recovery_key: &str) -> Result<MasterKeyHandle, NvModStatus> {
        self.insert_key(MasterKey::from_recovery_key(recovery_key))
    }

    fn export_recovery_key_impl(&self, key: MasterKeyHandle) -> Result<String, NvModStatus> {
        let k = self.keys.get(key.raw())?;
        Ok(k.to_recovery_key().as_str().to_owned())
    }

    fn destroy_key_impl(&self, key: MasterKeyHandle) -> Result<(), NvModStatus> {
        self.keys.remove(key.raw()).map(|_| ())
    }

    fn seal_with_key_impl(
        &self,
        key: MasterKeyHandle,
        domain: &str,
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, NvModStatus> {
        let k = self.keys.get(key.raw())?;
        seal_with_key(&k, domain, aad, plaintext).map_err(|e| map_vault_error(&e))
    }

    fn open_with_key_impl(
        &self,
        key: MasterKeyHandle,
        domain: &str,
        aad: &[u8],
        envelope: &[u8],
    ) -> Result<Vec<u8>, NvModStatus> {
        let k = self.keys.get(key.raw())?;
        open_with_key(&k, domain, aad, envelope)
            .map(|mut z| core::mem::take(&mut *z))
            .map_err(|e| map_vault_error(&e))
    }

    fn run_portable_impl(
        &self,
        request_id: u64,
        passphrase: &str,
        aad: &[u8],
        op: PortableOp<'_>,
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request_id;
            let res = match op {
                PortableOp::Seal { preset, plaintext } => {
                    seal_portable(passphrase, aad, plaintext, preset_to_params(preset))
                }
                PortableOp::Open { bundle } => {
                    open_portable(passphrase, aad, bundle).map(|mut z| core::mem::take(&mut *z))
                }
            }
            .map_err(|e| map_vault_error(&e));
            done(res);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            enum OwnedOp {
                Seal {
                    params: KdfParams,
                    plaintext: Zeroizing<Vec<u8>>,
                },
                Open {
                    bundle: Vec<u8>,
                },
            }
            let owned_op = match op {
                PortableOp::Seal { preset, plaintext } => OwnedOp::Seal {
                    params: preset_to_params(preset),
                    plaintext: Zeroizing::new(plaintext.to_vec()),
                },
                PortableOp::Open { bundle } => OwnedOp::Open {
                    bundle: bundle.to_vec(),
                },
            };
            let passphrase = Zeroizing::new(passphrase.to_owned());
            let aad = aad.to_vec();
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let mut map = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
                map.insert(request_id, Arc::clone(&cancel));
            }
            let done_slot = Arc::new(Mutex::new(Some(done)));
            let done_bg = Arc::clone(&done_slot);
            let inflight = Arc::clone(&self.inflight);
            let spawn_res = std::thread::Builder::new()
                .name("nv-vault-kdf".into())
                .spawn(move || {
                    let res = if cancel.load(Ordering::Acquire) {
                        Err(NvModStatus::Cancelled)
                    } else {
                        let out = match owned_op {
                            OwnedOp::Seal { params, plaintext } => {
                                seal_portable(&passphrase, &aad, &plaintext, params)
                            }
                            OwnedOp::Open { bundle } => open_portable(&passphrase, &aad, &bundle)
                                .map(|mut z| core::mem::take(&mut *z)),
                        }
                        .map_err(|e| map_vault_error(&e));
                        if cancel.load(Ordering::Acquire) {
                            Err(NvModStatus::Cancelled)
                        } else {
                            out
                        }
                    };
                    inflight
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&request_id);
                    if let Some(cb) = done_bg
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .take()
                    {
                        cb(res);
                    }
                });
            if spawn_res.is_err() {
                self.inflight
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&request_id);
                if let Some(cb) = done_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    cb(Err(NvModStatus::InternalError));
                }
            }
        }
    }

    fn seal_portable_impl(
        &self,
        request_id: u64,
        passphrase: &str,
        preset: KdfPreset,
        aad: &[u8],
        plaintext: &[u8],
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
    ) {
        self.run_portable_impl(
            request_id,
            passphrase,
            aad,
            PortableOp::Seal { preset, plaintext },
            done,
        );
    }

    fn open_portable_impl(
        &self,
        request_id: u64,
        passphrase: &str,
        aad: &[u8],
        bundle: &[u8],
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
    ) {
        self.run_portable_impl(
            request_id,
            passphrase,
            aad,
            PortableOp::Open { bundle },
            done,
        );
    }

    fn cancel_request_impl(&self, request_id: u64) {
        nativeview_abi::signal_cancel_flag(&self.inflight, request_id);
    }

    #[inline]
    const fn kdf_params_impl(&self, preset: KdfPreset) -> WireKdfParams {
        let p = preset_to_params(preset);
        WireKdfParams {
            mem_kib: p.m_cost_kib,
            iterations: p.t_cost,
            parallelism: p.p_cost,
        }
    }

    fn open_or_create_keychain_vault_impl(
        &self,
        service: &str,
        account: &str,
    ) -> Result<VaultHandle, NvModStatus> {
        let Some(store) = DirectSecureStoreClient::for_surface(SurfaceToken::NULL) else {
            return Err(NvModStatus::Unsupported);
        };
        let vault = KeychainVault::open_or_create(store, service, account)
            .map_err(|e| map_vault_error(&e))?;
        Ok(VaultHandle(self.vaults.insert(Mutex::new(vault))))
    }

    fn vault_recovery_key_impl(&self, vault: VaultHandle) -> Result<String, NvModStatus> {
        let v = self.vaults.get(vault.raw())?;
        let g = v.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(g.recovery_key().as_str().to_owned())
    }

    fn rotate_keychain_vault_impl(&self, vault: VaultHandle) -> Result<String, NvModStatus> {
        let v = self.vaults.get(vault.raw())?;
        let mut g = v.lock().unwrap_or_else(PoisonError::into_inner);
        let prev = g.rotate_key().map_err(|e| map_vault_error(&e))?;
        Ok(prev.to_recovery_key().as_str().to_owned())
    }

    fn seal_with_vault_impl(
        &self,
        vault: VaultHandle,
        domain: &str,
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, NvModStatus> {
        let v = self.vaults.get(vault.raw())?;
        let g = v.lock().unwrap_or_else(PoisonError::into_inner);
        g.seal(domain, aad, plaintext).map_err(|e| map_vault_error(&e))
    }

    fn open_with_vault_impl(
        &self,
        vault: VaultHandle,
        domain: &str,
        aad: &[u8],
        envelope: &[u8],
    ) -> Result<Vec<u8>, NvModStatus> {
        let v = self.vaults.get(vault.raw())?;
        let g = v.lock().unwrap_or_else(PoisonError::into_inner);
        g.open(domain, aad, envelope)
            .map(|mut z| core::mem::take(&mut *z))
            .map_err(|e| map_vault_error(&e))
    }

    fn close_vault_impl(&self, vault: VaultHandle) -> Result<(), NvModStatus> {
        self.vaults.remove(vault.raw()).map(|_| ())
    }
}

macro_rules! impl_vault_hybrid {
    ($ty:ty) => {
        impl VaultHybrid for $ty {
            #[inline]
            fn generate_key(&mut self) -> Result<MasterKeyHandle, NvModStatus> {
                self.generate_key_impl()
            }

            #[inline]
            fn import_recovery_key(&mut self, recovery_key: &str) -> Result<MasterKeyHandle, NvModStatus> {
                self.import_recovery_key_impl(recovery_key)
            }

            #[inline]
            fn export_recovery_key(&mut self, key: MasterKeyHandle) -> Result<String, NvModStatus> {
                self.export_recovery_key_impl(key)
            }

            #[inline]
            fn destroy_key(&mut self, key: MasterKeyHandle) -> Result<(), NvModStatus> {
                self.destroy_key_impl(key)
            }

            #[inline]
            fn seal_with_key(
                &mut self,
                key: MasterKeyHandle,
                domain: &str,
                aad: &[u8],
                plaintext: &[u8],
            ) -> Result<Vec<u8>, NvModStatus> {
                self.seal_with_key_impl(key, domain, aad, plaintext)
            }

            #[inline]
            fn open_with_key(
                &mut self,
                key: MasterKeyHandle,
                domain: &str,
                aad: &[u8],
                envelope: &[u8],
            ) -> Result<Vec<u8>, NvModStatus> {
                self.open_with_key_impl(key, domain, aad, envelope)
            }

            fn seal_portable(
                &mut self,
                request_id: u64,
                passphrase: &str,
                preset: KdfPreset,
                aad: &[u8],
                plaintext: &[u8],
                done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
            ) {
                self.seal_portable_impl(request_id, passphrase, preset, aad, plaintext, done);
            }

            fn seal_portable_cancel(&mut self, request_id: u64) {
                self.cancel_request_impl(request_id);
            }

            fn open_portable(
                &mut self,
                request_id: u64,
                passphrase: &str,
                aad: &[u8],
                bundle: &[u8],
                done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
            ) {
                self.open_portable_impl(request_id, passphrase, aad, bundle, done);
            }

            fn open_portable_cancel(&mut self, request_id: u64) {
                self.cancel_request_impl(request_id);
            }

            #[inline]
            fn kdf_params(&mut self, preset: KdfPreset) -> WireKdfParams {
                self.kdf_params_impl(preset)
            }

            #[inline]
            fn open_or_create_keychain_vault(
                &mut self,
                service: &str,
                account: &str,
            ) -> Result<VaultHandle, NvModStatus> {
                self.open_or_create_keychain_vault_impl(service, account)
            }

            #[inline]
            fn vault_recovery_key(&mut self, vault: VaultHandle) -> Result<String, NvModStatus> {
                self.vault_recovery_key_impl(vault)
            }

            #[inline]
            fn rotate_keychain_vault(&mut self, vault: VaultHandle) -> Result<String, NvModStatus> {
                self.rotate_keychain_vault_impl(vault)
            }

            #[inline]
            fn seal_with_vault(
                &mut self,
                vault: VaultHandle,
                domain: &str,
                aad: &[u8],
                plaintext: &[u8],
            ) -> Result<Vec<u8>, NvModStatus> {
                self.seal_with_vault_impl(vault, domain, aad, plaintext)
            }

            #[inline]
            fn open_with_vault(
                &mut self,
                vault: VaultHandle,
                domain: &str,
                aad: &[u8],
                envelope: &[u8],
            ) -> Result<Vec<u8>, NvModStatus> {
                self.open_with_vault_impl(vault, domain, aad, envelope)
            }

            #[inline]
            fn close_vault(&mut self, vault: VaultHandle) -> Result<(), NvModStatus> {
                self.close_vault_impl(vault)
            }
        }
    };
}

impl_vault_hybrid!(DirectVaultEngine);
impl_vault_hybrid!(&DirectVaultEngine);
