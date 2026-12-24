//! Cross-platform AEAD encrypted vault, OS keychain master-key storage (via
//! [`nativeview_secure_store::SecureStoreBackend`]), Argon2id portable transfer bundles, and
//! checksummed recovery keys.

#[macro_use]
pub mod spec;

pub mod direct;
mod envelope;
mod error;
mod key;
mod keychain;
pub mod runtime_service;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use direct::DirectVaultEngine;
pub use envelope::{
    ENVELOPE_MAGIC, ENVELOPE_VERSION, KdfParams, open_portable, open_with_key, seal_portable,
    seal_with_key,
};
pub use error::{VaultError, VaultResult};
pub use key::{MASTER_KEY_LEN, MasterKey, RECOVERY_KEY_PREFIX};
pub use keychain::KeychainVault;
#[cfg(not(target_arch = "wasm32"))]
pub use keychain::write_private_atomic_file;
pub use runtime_service::{
    register_vault_direct_service, unregister_vault_direct_service, vault_runtime_service,
    vault_runtime_service_with_engine, wire_to_direct_vault_service, VaultRuntimeServiceHandle,
    VaultRuntimeServiceOps,
};

#[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
#[link(wasm_import_module = "nv_vault")]
unsafe extern "C" {
    fn nv_vault_getrandom(ptr: *mut u8, len: usize) -> i32;
}

/// Fills `dest` with cryptographically secure random bytes from the host CSPRNG.
pub(crate) fn fill_random(dest: &mut [u8]) -> VaultResult<()> {
    #[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
    {
        if dest.is_empty() {
            return Ok(());
        }
        // SAFETY: `nv_vault_getrandom` writes at most `dest.len()` bytes into `dest` via Web Crypto.
        let rc = unsafe { nv_vault_getrandom(dest.as_mut_ptr(), dest.len()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(VaultError::Randomness(format!(
                "nv_vault_getrandom host import failed with status {rc}"
            )))
        }
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module)))]
    {
        getrandom::fill(dest).map_err(|e| VaultError::Randomness(e.to_string()))
    }
}

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
