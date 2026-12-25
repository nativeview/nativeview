//! Random numbers for the module that is loaded by itself: from its host.

use crate::error::SyncError;
use crate::random::SyncRandom;

#[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
#[link(wasm_import_module = "nv_sync")]
unsafe extern "C" {
    fn nv_sync_getrandom(ptr: *mut u8, len: usize) -> i32;
}

pub(super) struct HostRandom;

impl SyncRandom for HostRandom {
    #[cfg(not(target_arch = "wasm32"))]
    fn next_u64(&self) -> Result<u64, SyncError> {
        crate::random::SystemSyncRandom.next_u64()
    }

    #[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
    fn next_u64(&self) -> Result<u64, SyncError> {
        let mut bytes = [0u8; 8];
        // SAFETY: the import writes exactly `len` bytes to `ptr`, which `bytes` provides.
        let status = unsafe { nv_sync_getrandom(bytes.as_mut_ptr(), bytes.len()) };
        if status != 0 {
            return Err(SyncError::NoRandom);
        }
        Ok(u64::from_le_bytes(bytes))
    }

    /// Part of another program, it has no host. That program uses [`crate::SyncClient`].
    #[cfg(all(
        target_arch = "wasm32",
        not(all(feature = "cdylib", nv_runtime_module))
    ))]
    fn next_u64(&self) -> Result<u64, SyncError> {
        Err(SyncError::NoRandom)
    }
}
