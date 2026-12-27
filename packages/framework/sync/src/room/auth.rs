//! HMAC-SHA256 server operation proofs for cryptographically verified [`crate::RoomPolicy`] offers.
//!
//! When a room is configured with [`crate::RoomConfig::signing_key`], the server signs every
//! accepted CRDT record before fanning it out. Clients retain these proofs alongside remote
//! operations; if the server later restarts from an older backup and a client offers missing
//! foreign operations back via [`crate::SyncBody::Offer`], the room verifies each proof in
//! constant time instead of blindly trusting the offering client.

use nativeview_codec::ByteWriter;
use nativeview_crdt::CrdtRecord;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::wire::encode_record_into;
use nativeview_hash::sha256_bytes;

use crate::error::SyncError;
use crate::handles::RoomId;

/// Domain separation prefix for operation provenance tags.
const PROOF_DOMAIN: &[u8] = b"NVOP1";

/// Cryptographic proof attesting that the room server previously accepted `ops`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpProof {
    /// Operation id span covered by this proof.
    pub ops: IdSpan,
    /// 32-byte HMAC-SHA256 authentication tag.
    pub tag: [u8; 32],
}

/// Cryptographic provenance state of an offered record passed to room policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferProof {
    /// Server verified a valid HMAC-SHA256 signature created with this room's signing key.
    Verified,
    /// No valid server signature was verified (unsigned room or missing proof).
    Unverified,
}

/// Shared RFC 2104 HMAC-SHA256 streaming helper built directly on `nativeview_hash::sha256_bytes`
/// so both `sign_record` and tests execute the exact same single-buffer HMAC implementation.
fn hmac_sha256_with<E>(
    key: &[u8; 32],
    capacity_hint: usize,
    write_msg: impl FnOnce(&mut Vec<u8>) -> Result<(), E>,
) -> Result<[u8; 32], E> {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let mut buf = Vec::with_capacity(64 + capacity_hint);
    buf.extend_from_slice(&ipad);
    write_msg(&mut buf)?;
    let inner_digest = sha256_bytes(&buf);

    let mut outer = [0u8; 96];
    outer[..64].copy_from_slice(&opad);
    outer[64..].copy_from_slice(&inner_digest);
    Ok(sha256_bytes(&outer))
}

/// Pure RFC 2104 HMAC-SHA256 over a contiguous slice.
#[cfg(test)]
pub(crate) fn hmac_sha256(key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    match hmac_sha256_with(key, message.len(), |buf| {
        buf.extend_from_slice(message);
        Ok::<(), core::convert::Infallible>(())
    }) {
        Ok(tag) => tag,
        Err(never) => match never {},
    }
}

/// Constant-time 32-byte equality check.
#[inline]
pub(crate) fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Computes the canonical HMAC-SHA256 provenance proof for a borrowed accepted `record` in
/// `room_id` in a single buffer without cloning the record or copying intermediate payloads.
pub fn sign_record(
    key: &[u8; 32],
    room_id: RoomId,
    record: &CrdtRecord,
) -> Result<OpProof, SyncError> {
    let ops = record.op_ids();
    let tag = hmac_sha256_with(key, PROOF_DOMAIN.len() + 8 + 128, |buf| {
        buf.extend_from_slice(PROOF_DOMAIN);
        buf.extend_from_slice(&room_id.raw().to_le_bytes());
        ByteWriter::with_buf(buf, |w| encode_record_into(record, w))
    })?;
    Ok(OpProof { ops, tag })
}

/// Verifies `proof` against `key`, `room_id`, and `record` in constant time.
pub fn verify_record(
    key: &[u8; 32],
    room_id: RoomId,
    record: &CrdtRecord,
    proof: &OpProof,
) -> Result<bool, SyncError> {
    if proof.ops != record.op_ids() {
        return Ok(false);
    }
    let expected = sign_record(key, room_id, record)?;
    Ok(ct_eq_32(&expected.tag, &proof.tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc_4231_test_case_1() {
        // RFC 4231 Test Case 1: 20-byte key 0x0b*20 (zero-padded to block size 64 in HMAC-SHA256)
        // produces b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7.
        let mut key = [0u8; 32];
        key[..20].fill(0x0b);
        let expected: [u8; 32] = [
            0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
            0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
            0x2e, 0x32, 0xcf, 0xf7,
        ];
        let tag = hmac_sha256(&key, b"Hi There");
        assert_eq!(tag, expected);
        assert!(ct_eq_32(&tag, &expected));

        let mut flipped = key;
        flipped[0] ^= 1;
        assert_ne!(tag, hmac_sha256(&flipped, b"Hi There"));
        assert!(!ct_eq_32(&tag, &hmac_sha256(&key, b"Hi There!")));
    }
}
