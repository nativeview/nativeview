//! Cross-platform AEAD encrypted vault, OS keychain master-key storage (via
//! [`nativeview_secure_store::SecureStoreBackend`]), Argon2id portable transfer bundles, and
//! checksummed recovery keys.

mod envelope;
mod error;
mod key;
mod keychain;

pub use envelope::{
    ENVELOPE_MAGIC, ENVELOPE_VERSION, KdfParams, open_portable, open_with_key, seal_portable,
    seal_with_key,
};
pub use error::{VaultError, VaultResult};
pub use key::{MASTER_KEY_LEN, MasterKey, RECOVERY_KEY_PREFIX};
pub use keychain::KeychainVault;
#[cfg(not(target_arch = "wasm32"))]
pub use keychain::write_private_atomic_file;
