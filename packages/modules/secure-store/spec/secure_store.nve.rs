#![nve_hybrid_namespace(name = "secure_store")]

/// OS Keychain / Credential Manager host capability (`SERVICE_SECURE_STORE = 0x0012`).
#[nve_hybrid_module(
    name = "SecureStore",
    binding = "direct",
    impl = "host",
    interface_id = 0x0012
)]
pub trait SecureStoreSpec {
    /// Retrieves a stored secret for `(service, account)` (`Ok(None)` when absent).
    fn get(&self, service: String, account: String) -> Result<Option<Vec<u8>>, NveModStatus>;
    /// Stores or overwrites a secret for `(service, account)`.
    fn set(&self, service: String, account: String, secret: Vec<u8>) -> Result<(), NveModStatus>;
    /// Deletes a stored secret, returning `true` if an entry existed.
    fn delete(&self, service: String, account: String) -> Result<bool, NveModStatus>;
}
