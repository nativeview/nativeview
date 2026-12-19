//! Declarative Hybrid FFI specification for `nativeview-vault`.
//!
//! Cross-platform AEAD (`NVVT` v1 XChaCha20-Poly1305 + HKDF-SHA256), off-UI Argon2id portable
//! encrypted transfer bundles, checksummed Crockford Base32 recovery keys, and OS-keychain
//! master-key vaults shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "vault")]
pub mod ffi {
    /// Opaque handle to a zeroized 256-bit master key held inside the vault service.
    /// Raw key bytes never cross the language boundary or linger on managed heaps.
    #[nv_hybrid_handle(close = "destroy_key")]
    pub struct MasterKeyHandle;

    /// Opaque handle to an unlocked OS-keychain-backed vault anchored in secure storage.
    #[nv_hybrid_handle(close = "close_vault")]
    pub struct VaultHandle;

    /// Argon2id parameter preset for passphrase-wrapped portable transfer bundles.
    #[nv_hybrid_enum]
    pub enum KdfPreset {
        /// Production defaults (64 MiB memory, 3 iterations, 1 lane).
        Standard = 0,
        /// Lighter interactive profile for constrained devices (16 MiB memory, 2 iterations, 1 lane).
        Interactive = 1,
        /// Fast profile strictly for deterministic tests (256 KiB memory, 1 iteration, 1 lane).
        FastForTests = 2,
    }

    /// Concrete Argon2id parameters resolved for a `KdfPreset`.
    #[nv_hybrid_struct]
    pub struct KdfParams {
        /// Memory cost in kibibytes.
        pub mem_kib: u32,
        /// Number of Argon2id iterations.
        pub iterations: u32,
        /// Degree of parallelism (lanes).
        pub parallelism: u32,
    }

    /// Stateful encrypted vault service providing zeroized key handles, AEAD envelopes, async
    /// Argon2id portable bundles, and OS-keychain-anchored vaults.
    #[nv_hybrid_module(name = "Vault", binding = "direct", impl = "rust")]
    pub trait VaultSpec {
        /// Generates a fresh 256-bit master key from the OS CSPRNG and returns its opaque handle.
        fn generate_key(&self) -> Result<MasterKeyHandle, NvModStatus>;

        /// Parses and checksum-verifies a Crockford Base32 `NVVK-...` recovery key, returning an opaque key handle.
        fn import_recovery_key(&self, recovery_key: String) -> Result<MasterKeyHandle, NvModStatus>;

        /// Exports the master key behind `key` as a checksummed `NVVK-...` recovery key string.
        fn export_recovery_key(&self, key: MasterKeyHandle) -> Result<String, NvModStatus>;

        /// Zeroizes and destroys the master key handle.
        fn destroy_key(&self, key: MasterKeyHandle) -> Result<(), NvModStatus>;

        /// Encrypts `plaintext` with XChaCha20-Poly1305 under a HKDF-SHA256 subkey separated by `domain` and bound to `aad`.
        fn seal_with_key(
            &self,
            key: MasterKeyHandle,
            domain: String,
            aad: Vec<u8>,
            plaintext: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Authenticates and decrypts an `NVVT` v1 envelope previously created with `seal_with_key`.
        fn open_with_key(
            &self,
            key: MasterKeyHandle,
            domain: String,
            aad: Vec<u8>,
            envelope: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Encrypts `plaintext` into a passphrase-wrapped Argon2id portable bundle off the UI thread.
        async fn seal_portable(
            &self,
            passphrase: String,
            preset: KdfPreset,
            aad: Vec<u8>,
            plaintext: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Authenticates and decrypts an Argon2id portable bundle off the UI thread.
        async fn open_portable(
            &self,
            passphrase: String,
            aad: Vec<u8>,
            bundle: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Returns the concrete Argon2id cost parameters for `preset`.
        fn kdf_params(&self, preset: KdfPreset) -> KdfParams;

        /// Opens an existing master key from the host OS keychain at `(service, account)` or creates and persists a fresh one.
        fn open_or_create_keychain_vault(
            &self,
            service: String,
            account: String,
        ) -> Result<VaultHandle, NvModStatus>;

        /// Exports the active recovery key (`NVVK-...`) for an unlocked keychain vault handle.
        fn vault_recovery_key(&self, vault: VaultHandle) -> Result<String, NvModStatus>;

        /// Rotates the master key persisted in the OS keychain for `vault` and returns the previous key's recovery key for re-encryption.
        fn rotate_keychain_vault(&self, vault: VaultHandle) -> Result<String, NvModStatus>;

        /// Encrypts `plaintext` under the active master key of `vault` with domain separation and `aad`.
        fn seal_with_vault(
            &self,
            vault: VaultHandle,
            domain: String,
            aad: Vec<u8>,
            plaintext: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Authenticates and decrypts an envelope sealed by `seal_with_vault`.
        fn open_with_vault(
            &self,
            vault: VaultHandle,
            domain: String,
            aad: Vec<u8>,
            envelope: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Zeroizes and closes an unlocked keychain vault handle.
        fn close_vault(&self, vault: VaultHandle) -> Result<(), NvModStatus>;
    }
}

pub use ffi::*;
