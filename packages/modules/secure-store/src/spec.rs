#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "secure_store")]
pub mod ffi {
    /// OS Keychain / Credential Manager host capability (`interface_id = 0x0012`).
    #[nv_hybrid_module(
        name = "SecureStore",
        binding = "direct",
        impl = "host",
        interface_id = 0x0012,
        contract = "crate::SecureStoreRules"
    )]
    pub trait SecureStoreSpec {
        /// Retrieves a stored secret for `(service, account)` (`Ok(None)` when absent).
        fn get(&self, service: String, account: String) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Stores or overwrites a secret for `(service, account)`.
        fn set(&self, service: String, account: String, secret: Vec<u8>) -> Result<(), NvModStatus>;
        /// Deletes a stored secret, returning `true` if an entry existed.
        fn delete(&self, service: String, account: String) -> Result<bool, NvModStatus>;
    }
}
pub use ffi::*;
