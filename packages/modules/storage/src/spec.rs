#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "storage")]
pub mod ffi {
    /// Embedded crash-safe binary KV WAL store (`interface_id = 0x0018`, `impl = "rust"`).
    ///
    /// Contiguous `put` / `delete` runs inside a `StorageBatch` coalesce automatically into one
    /// atomic WAL `commit_batch` frame (1 `sync_data()` fsync), while `get` streams borrowed values
    /// directly into `BatchReplyWriter` with zero callee heap allocations.
    #[nv_hybrid_module(
        name = "Storage",
        binding = "direct",
        impl = "rust",
        interface_id = 0x0018
    )]
    #[batchable]
    pub trait StorageSpec {
        /// Reads the binary value stored under `(namespace, key)`, or `None` if absent.
        fn get(&self, namespace: String, key: Vec<u8>) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Inserts or replaces `(namespace, key) -> value` in the crash-safe WAL.
        fn put(&self, namespace: String, key: Vec<u8>, value: Vec<u8>) -> Result<(), NvModStatus>;
        /// Removes `(namespace, key)` from the WAL, returning `true` iff the key existed.
        fn delete(&self, namespace: String, key: Vec<u8>) -> Result<bool, NvModStatus>;
    }
}
pub use ffi::*;
