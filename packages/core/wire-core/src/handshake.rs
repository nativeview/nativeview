//! Bearer-token TLS 1.3 handshake messages (`Hello`, `HelloAck`, `Reject`) for `NvWireFrame` v2.

use nativeview_codec::{write_fixed, ByteReader, ByteSink, ByteWriter, CodecError, NvCodec, SliceWriter};

use crate::frame::NvWireError;
use crate::session::WireSessionId;

/// Default wire schema version negotiated during `Hello` / `HelloAck`.
pub const DEFAULT_WIRE_SCHEMA_VERSION: u16 = 2;

/// Capability flag: peer supports full `NV02` `SceneKeyframe` frames.
pub const NV_WIRE_CAP_SCENE_ARCHIVE: u32 = 1 << 0;
/// Capability flag: peer supports RFC 9221 unreliable datagrams.
pub const NV_WIRE_CAP_DATAGRAMS: u32 = 1 << 2;
/// Capability flag: peer speaks the opaque `NvWireKind::Rpc` request/reply lane.
pub const NV_WIRE_CAP_RPC: u32 = 1 << 4;
/// Capability flag: peer speaks the opaque `NvWireKind::Push` server-push lane.
pub const NV_WIRE_CAP_PUSH: u32 = 1 << 5;
/// Capability flag: peer opens/accepts a dedicated second QUIC/WebTransport bidi stream (stream 1)
/// for `Rpc | Push` frames so multi-MB keyframes on stream 0 never head-of-line-block them.
pub const NV_WIRE_CAP_DEDICATED_RPC_STREAM: u32 = 1 << 6;

const MAX_TOKEN_BYTES: usize = 512;
const MAX_CLIENT_NAME_BYTES: usize = 128;

/// Constant-time byte-slice equality check (prevents timing leaks on Bearer tokens).
#[inline]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let len_diff = (a.len() ^ b.len()) as u64;
    let min_len = a.len().min(b.len());
    let mut diff: u8 = 0;
    for i in 0..min_len {
        diff |= a[i] ^ b[i];
    }
    len_diff == 0 && diff == 0
}

/// Handshake rejection reason carried in `NvWireKind::Reject` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum NvWireRejectReason {
    /// Bearer token was missing or did not match the server's active token.
    Unauthorized = 1,
    /// Client and server wire schema versions are incompatible.
    SchemaVersionMismatch = 2,
    /// Client requested an unsupported wire protocol version.
    UnsupportedVersion = 3,
    /// Server reached its active peer limit or is temporarily overloaded.
    ServerBusy = 4,
    /// Client sent a frame exceeding the server's configured size cap.
    FrameTooLarge = 5,
}

impl NvWireRejectReason {
    /// Encodes this rejection reason and a UTF-8 `detail` message (clipped safely to <= 256 bytes).
    pub fn encode(self, detail: &str) -> Vec<u8> {
        let mut clipped_len = detail.len().min(256);
        while clipped_len > 0 && !detail.is_char_boundary(clipped_len) {
            clipped_len -= 1;
        }
        let detail_bytes = &detail.as_bytes()[..clipped_len];
        let mut w = ByteWriter::with_capacity(4 + clipped_len);
        w.write_u8(self as u8);
        w.write_u8(0);
        w.write_u16(clipped_len as u16);
        w.write_raw(detail_bytes);
        w.into_bytes()
    }

    /// Decodes a `Reject` payload into `(reason, detail)`.
    pub fn decode(bytes: &[u8]) -> Result<(Self, String), NvWireError> {
        if bytes.len() < 4 {
            return Err(NvWireError::Truncated {
                expected: 4,
                actual: bytes.len(),
            });
        }
        let mut r = ByteReader::new(bytes);
        let reason = Self::from_repr(r.read_u8()?)
            .ok_or(NvWireError::InvalidPayload("unknown reject reason"))?;
        r.expect_zero(1)?;
        let detail_len = usize::from(r.read_u16()?);
        if r.remaining() != detail_len {
            return Err(NvWireError::InvalidPayload("reject detail length mismatch"));
        }
        let detail = std::str::from_utf8(r.read_exact(detail_len)?)
            .map_err(|_| NvWireError::InvalidUtf8)?
            .to_owned();
        Ok((reason, detail))
    }
}

/// Client `Hello` payload carrying the real Bearer token over TLS 1.3 (never derived from a hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvWireHello {
    /// Wire schema version requested by the client (defaults to [`DEFAULT_WIRE_SCHEMA_VERSION`]).
    pub schema_version: u16,
    /// Bitmask of `NV_WIRE_CAP_*` capabilities advertised by the client.
    pub capabilities: u32,
    /// Bearer authentication token presented over TLS 1.3 (max 512 bytes).
    pub bearer_token: String,
    /// Human-readable client label for diagnostics and logs (max 128 bytes).
    pub client_name: String,
}

impl NvWireHello {
    /// Creates a new `Hello` payload with default schema version and standard client capabilities.
    pub fn new(bearer_token: impl Into<String>, client_name: impl Into<String>) -> Self {
        Self {
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            capabilities: NV_WIRE_CAP_SCENE_ARCHIVE
                | NV_WIRE_CAP_DATAGRAMS
                | NV_WIRE_CAP_RPC
                | NV_WIRE_CAP_PUSH,
            bearer_token: bearer_token.into(),
            client_name: client_name.into(),
        }
    }

    /// Encodes this `Hello` payload into little-endian wire bytes.
    pub fn encode(&self) -> Result<Vec<u8>, NvWireError> {
        let token = self.bearer_token.as_bytes();
        let name = self.client_name.as_bytes();
        if token.len() > MAX_TOKEN_BYTES {
            return Err(NvWireError::InvalidPayload("bearer token exceeds 512 bytes"));
        }
        if name.len() > MAX_CLIENT_NAME_BYTES {
            return Err(NvWireError::InvalidPayload("client name exceeds 128 bytes"));
        }
        let mut w = ByteWriter::with_capacity(10 + token.len() + name.len());
        w.write_u16(self.schema_version);
        w.write_u32(self.capabilities);
        w.write_u16(token.len() as u16);
        w.write_u16(name.len() as u16);
        w.write_raw(token);
        w.write_raw(name);
        Ok(w.into_bytes())
    }

    /// Decodes and validates a `Hello` payload from raw frame payload bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, NvWireError> {
        if bytes.len() < 10 {
            return Err(NvWireError::Truncated {
                expected: 10,
                actual: bytes.len(),
            });
        }
        let mut r = ByteReader::new(bytes);
        let schema_version = r.read_u16()?;
        let capabilities = r.read_u32()?;
        let token_len = usize::from(r.read_u16()?);
        let name_len = usize::from(r.read_u16()?);
        if token_len > MAX_TOKEN_BYTES || name_len > MAX_CLIENT_NAME_BYTES {
            return Err(NvWireError::InvalidPayload("hello string exceeds limit"));
        }
        if r.remaining() != token_len + name_len {
            return Err(NvWireError::InvalidPayload("hello payload length mismatch"));
        }
        let bearer_token = std::str::from_utf8(r.read_exact(token_len)?)
            .map_err(|_| NvWireError::InvalidUtf8)?
            .to_owned();
        let client_name = std::str::from_utf8(r.read_exact(name_len)?)
            .map_err(|_| NvWireError::InvalidUtf8)?
            .to_owned();
        Ok(Self {
            schema_version,
            capabilities,
            bearer_token,
            client_name,
        })
    }
}

/// Server `HelloAck` payload confirming session ID and negotiated capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvWireHelloAck {
    /// Non-zero server-assigned session identifier.
    pub session_id: WireSessionId,
    /// Negotiated wire schema version.
    pub schema_version: u16,
    /// Bitmask of `NV_WIRE_CAP_*` capabilities supported by the server.
    pub server_capabilities: u32,
}

impl NvWireHelloAck {
    /// Exact encoded byte length of a `HelloAck` payload (`12` bytes).
    pub const ENCODED_LEN: usize = 12;

    #[inline]
    fn write_to_sink<S: ByteSink>(&self, w: &mut S) -> Result<(), CodecError> {
        w.put_u32(self.session_id.0)?;
        w.put_u16(self.schema_version)?;
        w.put_zeroes(2)?;
        w.put_u32(self.server_capabilities)
    }

    /// Writes this `HelloAck` payload directly into a fixed 12-byte buffer without allocating.
    #[inline]
    pub fn write_into(&self, dst: &mut [u8; Self::ENCODED_LEN]) -> Result<(), CodecError> {
        let mut w = SliceWriter::new(dst);
        self.write_to_sink(&mut w)?;
        w.finish()
    }

    /// Encodes this `HelloAck` payload into a fixed 12-byte stack array.
    #[inline]
    pub fn encode(&self) -> [u8; Self::ENCODED_LEN] {
        write_fixed::<{ Self::ENCODED_LEN }>(|w| self.write_to_sink(w))
    }

    /// Decodes and validates a 12-byte `HelloAck` payload.
    pub fn decode(bytes: &[u8]) -> Result<Self, NvWireError> {
        if bytes.len() != Self::ENCODED_LEN {
            return Err(NvWireError::Truncated {
                expected: Self::ENCODED_LEN,
                actual: bytes.len(),
            });
        }
        let mut r = ByteReader::new(bytes);
        let session_id = WireSessionId(r.read_u32()?);
        let schema_version = r.read_u16()?;
        r.expect_zero(2)?;
        let server_capabilities = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            session_id,
            schema_version,
            server_capabilities,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_detail_clips_on_utf8_char_boundary() {
        let detail = "€".repeat(100);
        assert_eq!(detail.len(), 300);
        let bytes = NvWireRejectReason::Unauthorized.encode(&detail);
        let (reason, decoded) = NvWireRejectReason::decode(&bytes).expect("must decode valid UTF-8");
        assert_eq!(reason, NvWireRejectReason::Unauthorized);
        assert_eq!(decoded.len(), 255);
        assert_eq!(decoded, "€".repeat(85));
    }
}
