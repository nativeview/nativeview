//! OS keychain-backed vault manager built on [`nativeview_secure_store::SecureStoreBackend`].

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_secure_store::SecureStoreBackend;
use zeroize::Zeroizing;

use crate::envelope::{KdfParams, open_portable, open_with_key, seal_portable, seal_with_key};
use crate::error::{VaultError, VaultResult};
use crate::key::MasterKey;

const KEY_BUNDLE_AAD: &[u8] = b"nativeview-vault:master-key-transfer:v1";

/// High-level encrypted vault anchored in the host OS keychain (`nativeview-secure-store`).
///
/// Works identically across macOS/iOS Keychain, Windows Credential Manager, Linux Secret Service,
/// Android Keystore, and in-memory test backends (`MemorySecureStore`).
pub struct KeychainVault<S: SecureStoreBackend> {
    store: S,
    service: String,
    account: String,
    master_key: MasterKey,
}

impl<S: SecureStoreBackend> KeychainVault<S> {
    /// Load an existing 256-bit master key from `store` at `(service, account)` without creating
    /// a new key if none is present.
    ///
    /// Returns `Ok(Ok(vault))` if a key exists, or `Ok(Err(store))` (returning `store` untouched)
    /// when no entry is stored yet.
    pub fn open_existing(
        store: S,
        service: impl Into<String>,
        account: impl Into<String>,
    ) -> VaultResult<Result<Self, S>> {
        let service = service.into();
        let account = account.into();
        if service.is_empty() || account.is_empty() {
            return Err(VaultError::InvalidKey(
                "keychain service and account must not be empty".to_owned(),
            ));
        }

        match store
            .get(&service, &account)
            .map_err(|e| VaultError::SecureStore(e.to_string()))?
        {
            Some(existing) => {
                let existing = Zeroizing::new(existing);
                let master_key = MasterKey::from_slice(&existing)?;
                Ok(Ok(Self {
                    store,
                    service,
                    account,
                    master_key,
                }))
            }
            None => Ok(Err(store)),
        }
    }

    /// Persist `master_key` into `store` at `(service, account)` and return an unlocked vault.
    ///
    /// On error, returns `(store, err)` so callers retain ownership of `store` for retries.
    pub fn create_with_key(
        store: S,
        service: impl Into<String>,
        account: impl Into<String>,
        master_key: MasterKey,
    ) -> Result<Self, (S, VaultError)> {
        let service = service.into();
        let account = account.into();
        if service.is_empty() || account.is_empty() {
            return Err((
                store,
                VaultError::InvalidKey("keychain service and account must not be empty".to_owned()),
            ));
        }
        if let Err(e) = store.set(&service, &account, master_key.as_bytes()) {
            return Err((store, VaultError::SecureStore(e.to_string())));
        }
        Ok(Self {
            store,
            service,
            account,
            master_key,
        })
    }

    /// Load an existing 256-bit master key from `store` at `(service, account)`, or generate and
    /// persist a new one on first launch.
    pub fn open_or_create(
        store: S,
        service: impl Into<String>,
        account: impl Into<String>,
    ) -> VaultResult<Self> {
        let service = service.into();
        let account = account.into();
        match Self::open_existing(store, service.clone(), account.clone())? {
            Ok(vault) => Ok(vault),
            Err(store) => {
                let fresh = MasterKey::generate()?;
                Self::create_with_key(store, service, account, fresh).map_err(|(_, e)| e)
            }
        }
    }

    /// Consume the vault and return the underlying [`SecureStoreBackend`] (zeroizing the in-memory
    /// master key on drop).
    #[must_use]
    pub fn into_store(self) -> S {
        self.store
    }

    /// Borrow the underlying [`SecureStoreBackend`] (for inspection or DevTools wiring).
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Returns the OS keychain service identifier anchoring this vault's master key.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Returns the OS keychain account identifier anchoring this vault's master key.
    #[must_use]
    pub fn account(&self) -> &str {
        &self.account
    }

    /// Borrow the active master key (e.g. for custom domain sealing).
    #[must_use]
    pub fn master_key(&self) -> &MasterKey {
        &self.master_key
    }

    /// Export the active master key as a checksummed Crockford Base32 recovery key for paper
    /// backup or transfer to another device's OS keychain.
    #[must_use]
    pub fn recovery_key(&self) -> Zeroizing<String> {
        self.master_key.to_recovery_key()
    }

    /// Import a recovery key from another device or backup, persisting it into this device's OS
    /// keychain as the new active master key.
    pub fn import_recovery_key(&mut self, recovery_key: &str) -> VaultResult<()> {
        let key = MasterKey::from_recovery_key(recovery_key)?;
        self.store
            .set(&self.service, &self.account, key.as_bytes())
            .map_err(|e| VaultError::SecureStore(e.to_string()))?;
        self.master_key = key;
        Ok(())
    }

    /// Export the active master key inside an Argon2id passphrase-wrapped transfer bundle.
    pub fn export_key_bundle(&self, passphrase: &str, params: KdfParams) -> VaultResult<Vec<u8>> {
        seal_portable(passphrase, KEY_BUNDLE_AAD, self.master_key.as_bytes(), params)
    }

    /// Unwrap a passphrase-protected master key transfer bundle and install it into this device's
    /// OS keychain.
    pub fn import_key_bundle(&mut self, passphrase: &str, bundle: &[u8]) -> VaultResult<()> {
        let raw = open_portable(passphrase, KEY_BUNDLE_AAD, bundle)?;
        let key = MasterKey::from_slice(&raw)?;
        self.store
            .set(&self.service, &self.account, key.as_bytes())
            .map_err(|e| VaultError::SecureStore(e.to_string()))?;
        self.master_key = key;
        Ok(())
    }

    /// Rotate the master key in the OS keychain and return the previous key so callers can
    /// re-encrypt persisted vault blobs atomically.
    pub fn rotate_key(&mut self) -> VaultResult<MasterKey> {
        let fresh = MasterKey::generate()?;
        self.store
            .set(&self.service, &self.account, fresh.as_bytes())
            .map_err(|e| VaultError::SecureStore(e.to_string()))?;
        let previous = std::mem::replace(&mut self.master_key, fresh);
        Ok(previous)
    }

    /// Encrypt `plaintext` under the active keychain-backed master key with domain separation.
    pub fn seal(&self, domain: &str, aad: &[u8], plaintext: &[u8]) -> VaultResult<Vec<u8>> {
        seal_with_key(&self.master_key, domain, aad, plaintext)
    }

    /// Authenticate and decrypt an envelope sealed by [`Self::seal`].
    pub fn open(
        &self,
        domain: &str,
        aad: &[u8],
        envelope: &[u8],
    ) -> VaultResult<Zeroizing<Vec<u8>>> {
        open_with_key(&self.master_key, domain, aad, envelope)
    }

    /// Atomically encrypt and write `plaintext` to a local file (unique temp file -> rename) with
    /// owner-only permissions (`0600`) on Unix.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_encrypted_file(
        &self,
        path: &Path,
        domain: &str,
        aad: &[u8],
        plaintext: &[u8],
    ) -> VaultResult<()> {
        let ciphertext = self.seal(domain, aad, plaintext)?;
        write_private_atomic_file(path, &ciphertext)
    }

    /// Read and decrypt a local vault file written by [`Self::write_encrypted_file`].
    /// Returns `Ok(None)` when `path` does not exist yet.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_encrypted_file(
        &self,
        path: &Path,
        domain: &str,
        aad: &[u8],
    ) -> VaultResult<Option<Zeroizing<Vec<u8>>>> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(VaultError::Io(e.to_string())),
        };
        self.open(domain, aad, &bytes).map(Some)
    }
}

#[cfg(not(target_arch = "wasm32"))]
static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomically write `bytes` to `path` via a unique sibling temp file created exclusively with
/// owner-only permissions (`0600` on Unix) and fsynced before rename.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_private_atomic_file(path: &Path, bytes: &[u8]) -> VaultResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| VaultError::Io(e.to_string()))?;
    }
    let tmp_path = unique_temp_path(path);
    if let Err(err) = write_private_new_file(&tmp_path, bytes) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        VaultError::Io(e.to_string())
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let stem = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault");
    let file_name = format!(".{stem}.{pid}.{seq}.tmp");
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file_name),
        _ => PathBuf::from(file_name),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_private_new_file(path: &Path, bytes: &[u8]) -> VaultResult<()> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| VaultError::Io(e.to_string()))?;
        file.write_all(bytes)
            .map_err(|e| VaultError::Io(e.to_string()))?;
        file.sync_all()
            .map_err(|e| VaultError::Io(e.to_string()))
    }
    #[cfg(not(unix))]
    {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map_err(|e| VaultError::Io(e.to_string()))?;
        file.write_all(bytes)
            .map_err(|e| VaultError::Io(e.to_string()))?;
        file.sync_all()
            .map_err(|e| VaultError::Io(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_secure_store::MemorySecureStore;

    #[test]
    fn keychain_vault_roundtrip_and_persistence() {
        let store = MemorySecureStore::new();
        let vault1 = KeychainVault::open_or_create(store, "de.lexde.test", "master")
            .expect("open_or_create");
        let expected_key = vault1.master_key().clone();
        let ct = vault1
            .seal("matter-vault", b"v1", b"Max Mustermann -> [[PERSON_1]]")
            .expect("seal");

        // Second launch against same keychain reloads identical master key.
        let vault2 = KeychainVault::open_or_create(vault1.into_store(), "de.lexde.test", "master")
            .expect("reload");
        assert_eq!(&expected_key, vault2.master_key());
        let pt = vault2.open("matter-vault", b"v1", &ct).expect("open");
        assert_eq!(pt.as_slice(), b"Max Mustermann -> [[PERSON_1]]");
    }

    #[test]
    fn tamper_domain_aad_and_wrong_key_fail_closed() {
        let store_a = MemorySecureStore::new();
        let store_b = MemorySecureStore::new();
        let va = KeychainVault::open_or_create(store_a, "svc", "acc").expect("va");
        let vb = KeychainVault::open_or_create(store_b, "svc", "acc").expect("vb");
        let mut ct = va.seal("dom-a", b"aad-1", b"secret").expect("seal");

        assert_eq!(
            vb.open("dom-a", b"aad-1", &ct).unwrap_err(),
            VaultError::AuthenticationFailed
        );
        assert_eq!(
            va.open("dom-b", b"aad-1", &ct).unwrap_err(),
            VaultError::AuthenticationFailed
        );
        assert_eq!(
            va.open("dom-a", b"aad-2", &ct).unwrap_err(),
            VaultError::AuthenticationFailed
        );
        // Flip one ciphertext bit -> must fail authentication.
        let last = ct.len() - 1;
        ct[last] ^= 0x01;
        assert_eq!(
            va.open("dom-a", b"aad-1", &ct).unwrap_err(),
            VaultError::AuthenticationFailed
        );
    }

    #[test]
    fn recovery_key_roundtrip_transfers_across_devices_and_detects_typos() {
        let device_a = KeychainVault::open_or_create(MemorySecureStore::new(), "svc", "acc")
            .expect("device_a");
        let sealed_on_a = device_a.seal("vault", b"aad", b"case-data").expect("seal");
        let recovery = device_a.recovery_key();
        assert!(recovery.starts_with("NVVK-"));

        // Corrupt a single character -> checksum must reject.
        let mut broken = recovery.to_string();
        let last = broken.pop().unwrap();
        broken.push(if last == '0' { '2' } else { '0' });
        assert!(matches!(
            MasterKey::from_recovery_key(&broken),
            Err(VaultError::InvalidRecoveryKey(_))
        ));

        // Transfer to Device B with lowercase / spaces / Crockford aliases.
        let mut device_b = KeychainVault::open_or_create(MemorySecureStore::new(), "svc", "acc")
            .expect("device_b");
        device_b
            .import_recovery_key(&recovery.to_lowercase().replace('-', " "))
            .expect("import recovery key");
        let pt = device_b
            .open("vault", b"aad", &sealed_on_a)
            .expect("decrypt on device b");
        assert_eq!(pt.as_slice(), b"case-data");
    }

    #[test]
    fn portable_passphrase_bundle_and_key_bundle_transfer() {
        let device_a = KeychainVault::open_or_create(MemorySecureStore::new(), "svc", "acc")
            .expect("device_a");
        let sealed_vault = device_a.seal("vault", b"hdr", b"secret-vault").expect("seal");

        let bundle = device_a
            .export_key_bundle("starke-kanzlei-passphrase", KdfParams::fast_for_tests())
            .expect("export bundle");
        let mut device_b = KeychainVault::open_or_create(MemorySecureStore::new(), "svc", "acc")
            .expect("device_b");

        assert_eq!(
            device_b
                .import_key_bundle("falsche-passphrase", &bundle)
                .unwrap_err(),
            VaultError::AuthenticationFailed
        );
        device_b
            .import_key_bundle("starke-kanzlei-passphrase", &bundle)
            .expect("import bundle");
        assert_eq!(
            device_b.open("vault", b"hdr", &sealed_vault).expect("open").as_slice(),
            b"secret-vault"
        );

        // Direct portable payload sealing/opening.
        let portable = seal_portable(
            "transfer-secret",
            b"lexvault-v1",
            b"{\"entries\":[]}",
            KdfParams::fast_for_tests(),
        )
        .expect("seal_portable");
        let opened = open_portable("transfer-secret", b"lexvault-v1", &portable).expect("open");
        assert_eq!(opened.as_slice(), b"{\"entries\":[]}");
    }

    #[test]
    fn encrypted_file_roundtrip_and_key_rotation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sub/vault.enc");
        let mut vault = KeychainVault::open_or_create(MemorySecureStore::new(), "svc", "acc")
            .expect("vault");
        assert!(vault.read_encrypted_file(&path, "d", b"a").expect("none").is_none());

        vault
            .write_encrypted_file(&path, "d", b"a", b"geheime-mandatsdaten")
            .expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "vault file must have 0600 permissions");
        }
        let raw_disk = fs::read(&path).expect("raw disk");
        assert!(
            !raw_disk.windows(7).any(|w| w == b"geheime"),
            "plaintext leaked to disk"
        );
        let read_back = vault
            .read_encrypted_file(&path, "d", b"a")
            .expect("read")
            .expect("some");
        assert_eq!(read_back.as_slice(), b"geheime-mandatsdaten");

        let old_key = vault.rotate_key().expect("rotate");
        // Old blob no longer decrypts under new key, still decrypts under returned old_key.
        assert_eq!(
            vault.read_encrypted_file(&path, "d", b"a").unwrap_err(),
            VaultError::AuthenticationFailed
        );
        let recovered = open_with_key(&old_key, "d", b"a", &raw_disk).expect("old key decrypt");
        assert_eq!(recovered.as_slice(), b"geheime-mandatsdaten");
    }

    #[test]
    fn open_existing_leaves_empty_keychain_untouched_until_create_with_key() {
        let store = MemorySecureStore::new();
        let store = match KeychainVault::open_existing(store, "svc", "acc").expect("open_existing")
        {
            Ok(_) => panic!("expected no existing key"),
            Err(store) => store,
        };
        assert_eq!(store.get("svc", "acc").expect("get"), None);

        let key = MasterKey::generate().expect("gen");
        let expected = key.clone();
        let vault = KeychainVault::create_with_key(store, "svc", "acc", key)
            .map_err(|(_, e)| e)
            .expect("create_with_key");
        assert_eq!(vault.master_key(), &expected);

        let reopened = match KeychainVault::open_existing(vault.into_store(), "svc", "acc")
            .expect("reopen")
        {
            Ok(v) => v,
            Err(_) => panic!("expected stored key"),
        };
        assert_eq!(reopened.master_key(), &expected);
    }
}
