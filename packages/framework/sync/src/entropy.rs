//! Random numbers from the operating system or the browser.

#[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
#[link(wasm_import_module = "nv_sync")]
unsafe extern "C" {
    fn nv_sync_getrandom(ptr: *mut u8, len: usize) -> i32;
}

/// Draws a random number nobody can guess.
///
/// # Panics
///
/// When the system has no source of random numbers. Going on with a guessable or repeated number
/// would let two peers share an id.
pub(crate) fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    #[cfg(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module))]
    {
        // SAFETY: the import writes exactly `len` bytes to `ptr`, which `bytes` provides.
        let status = unsafe { nv_sync_getrandom(bytes.as_mut_ptr(), bytes.len()) };
        assert_eq!(status, 0, "the host has no random numbers");
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module)))]
    getrandom::fill(&mut bytes).expect("the system has no random numbers");
    u64::from_le_bytes(bytes)
}
