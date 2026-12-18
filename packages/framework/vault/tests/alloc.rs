//! Allocation guards for the keyed envelope hot path: sealing and opening allocate a fixed number
//! of buffers (header, authenticated AAD, ciphertext/plaintext) whatever the payload size, and a
//! rejected envelope fails before any AEAD work.

use nativeview_test_support::count_allocs;
use nativeview_vault::{MasterKey, VaultError, open_with_key, seal_with_key};

nativeview_test_support::install_counting_allocator!();

const DOMAIN: &str = "alloc.notes";
const AAD: &[u8] = b"record:7";

#[test]
fn keyed_seal_and_open_allocate_a_fixed_count_independent_of_payload_size() {
    let key = MasterKey::from_bytes([3u8; 32]);
    let mut counts = Vec::new();
    for size in [0usize, 64, 4 * 1024, 256 * 1024] {
        let plaintext = vec![0x11u8; size];
        let (sealed, seal_allocs) =
            count_allocs(|| seal_with_key(&key, DOMAIN, AAD, &plaintext).expect("seal"));
        let (opened, open_allocs) =
            count_allocs(|| open_with_key(&key, DOMAIN, AAD, &sealed).expect("open"));
        assert_eq!(opened.as_slice(), plaintext.as_slice());
        counts.push((size, seal_allocs, open_allocs));
    }
    let (_, seal0, open0) = counts[0];
    for &(size, seal, open) in &counts {
        assert_eq!((seal, open), (seal0, open0), "allocation count grew with payload size {size}: {counts:?}");
    }
    assert!(seal0 <= 4 && open0 <= 3, "keyed envelope allocations regressed: {counts:?}");
}

#[test]
fn truncated_envelope_is_rejected_without_allocating() {
    let key = MasterKey::from_bytes([3u8; 32]);
    let (result, allocs) = count_allocs(|| open_with_key(&key, DOMAIN, AAD, &[0u8; 8]));
    assert!(matches!(result, Err(VaultError::InvalidEnvelope(_))));
    // The error message is the only allocation.
    assert!(allocs <= 1, "{allocs} allocations for an early rejection");
}
