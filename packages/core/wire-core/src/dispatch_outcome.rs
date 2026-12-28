//! Fixed-size, zero-allocation codec for [`NvWireKind::DispatchOutcome`] (`19`).
//!
//! Carries `(event_sequence: u32 LE, dispatch_flags: u32 LE)` from the pair server back to the
//! originating peer so paired native thin clients can route unconsumed close requests through
//! `LaidOutScene::dispatch_routing_close_request` (`[INV:close-request-single-path]`).

use nativeview_abi::{ByteLen, DispatchResult};
use nativeview_codec::ByteReader;

use crate::frame::{
    encode_wire_frame_into_slice, NvWireChannel, NvWireError, NvWireHeader, NvWireKind,
    NV_WIRE_FLAG_XXH64, NV_WIRE_HEADER_SIZE, NV_WIRE_TRAILER_SIZE,
};

/// Fixed payload length of [`NvWireKind::DispatchOutcome`] (`u32 LE event_sequence` + `u32 LE dispatch_flags`).
pub const DISPATCH_OUTCOME_PAYLOAD_LEN: usize = 8;

/// Total wire frame length of an XXH64-checksummed [`NvWireKind::DispatchOutcome`] frame (`16 + 8 + 8`).
pub const DISPATCH_OUTCOME_WIRE_LEN: usize =
    NV_WIRE_HEADER_SIZE + DISPATCH_OUTCOME_PAYLOAD_LEN + NV_WIRE_TRAILER_SIZE;

/// Encodes a [`NvWireKind::DispatchOutcome`] payload into a fixed 8-byte array (zero heap allocs).
#[inline]
pub const fn encode_dispatch_outcome_payload(
    event_sequence: u32,
    outcome: DispatchResult,
) -> [u8; DISPATCH_OUTCOME_PAYLOAD_LEN] {
    let seq = event_sequence.to_le_bytes();
    let flags = outcome.bits().to_le_bytes();
    [
        seq[0], seq[1], seq[2], seq[3], flags[0], flags[1], flags[2], flags[3],
    ]
}

/// Encodes a complete XXH64-checksummed [`NvWireKind::DispatchOutcome`] wire frame onto the stack
/// (`DISPATCH_OUTCOME_WIRE_LEN` bytes, zero heap allocations).
#[inline]
pub fn encode_dispatch_outcome_frame(
    sequence: u32,
    event_sequence: u32,
    outcome: DispatchResult,
) -> Result<[u8; DISPATCH_OUTCOME_WIRE_LEN], NvWireError> {
    let payload = encode_dispatch_outcome_payload(event_sequence, outcome);
    let header = NvWireHeader {
        channel: NvWireChannel::Control,
        kind: NvWireKind::DispatchOutcome,
        flags: NV_WIRE_FLAG_XXH64,
        sequence,
        payload_len: ByteLen(DISPATCH_OUTCOME_PAYLOAD_LEN as u32),
    };
    let mut buf = [0u8; DISPATCH_OUTCOME_WIRE_LEN];
    encode_wire_frame_into_slice(header, &payload, &mut buf)?;
    Ok(buf)
}

/// Decodes a [`NvWireKind::DispatchOutcome`] payload into `(event_sequence, DispatchResult)`.
///
/// Rejects payloads whose length differs from [`DISPATCH_OUTCOME_PAYLOAD_LEN`] or that set
/// unrecognized reserved `DispatchResult` bits.
#[inline]
pub fn decode_dispatch_outcome_payload(
    payload: &[u8],
) -> Result<(u32, DispatchResult), NvWireError> {
    if payload.len() != DISPATCH_OUTCOME_PAYLOAD_LEN {
        return Err(NvWireError::InvalidPayload(
            "DispatchOutcome payload must be exactly 8 bytes",
        ));
    }
    let mut r = ByteReader::new(payload);
    let event_sequence = r.read_u32()?;
    let raw_flags = r.read_u32()?;
    let outcome = DispatchResult::from_bits_truncate(raw_flags);
    if outcome.bits() != raw_flags {
        return Err(NvWireError::InvalidPayload("unknown DispatchOutcome flags"));
    }
    if outcome.contains(DispatchResult::UNCONSUMED_KEY | DispatchResult::KEY_DEFAULT_PREVENTED) {
        return Err(NvWireError::InvalidPayload(
            "contradictory DispatchOutcome key flags",
        ));
    }
    Ok((event_sequence, outcome))
}
