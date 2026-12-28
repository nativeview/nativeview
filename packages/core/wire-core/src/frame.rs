//! `NvWireFrame` v2 binary framing: 16-byte fixed little-endian header + payload + optional 8-byte
//! `XXH64` integrity trailer (`nativeview_abi::xxh64`).
//!
//! Zero custom ARQ, zero SACK bitmaps, zero hand-rolled UDP fragmentation — QUIC / WebTransport /
//! TLS WebSocket provides transport encryption, congestion control, multiplexing, and framing.

use std::fmt;

use nativeview_abi::{xxh64, ByteLen};
use nativeview_codec::{write_fixed, ByteReader, ByteSink, ByteWriter, CodecError, NvCodec, SliceWriter};

/// 2-byte ASCII magic identifying `NvWireFrame` v2 packets (`"NW"`).
pub const NV_WIRE_MAGIC: [u8; 2] = *b"NW";

/// Current `NvWireFrame` protocol version (`2`).
pub const NV_WIRE_VERSION: u8 = 2;

/// Fixed 16-byte little-endian header size (8-byte aligned).
pub const NV_WIRE_HEADER_SIZE: usize = 16;

/// Optional trailing `XXH64` checksum length in bytes.
pub const NV_WIRE_TRAILER_SIZE: usize = 8;

/// Domain-separated `XXH64` seed for `NvWireFrame` v2 trailers.
pub const NV_WIRE_XXH64_SEED: u64 = 0x4E56_4557_4952_4532; // "NV_WIRE2"

/// Default per-frame payload allocation guard (`16 MiB`).
pub const DEFAULT_MAX_WIRE_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Absolute upper cap on frame payload length (`64 MiB`).
pub const MAX_WIRE_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Header flag: an 8-byte little-endian `XXH64` checksum trailer follows the payload.
pub const NV_WIRE_FLAG_XXH64: u8 = 1 << 0;

/// Header flag: frame is intended for RFC 9221 unreliable QUIC/WebTransport datagrams.
pub const NV_WIRE_FLAG_DATAGRAM: u8 = 1 << 1;

/// Logical multiplexed channel identifier for `NvWireFrame`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum NvWireChannel {
    /// Handshake, heartbeats, acks, hot-patch, and session teardown.
    Control = 0,
    /// Full `NV02` keyframes and incremental scene command deltas.
    UiScene = 1,
    /// Upstream input event batches from client to host.
    InputEvents = 3,
    /// CRDT document synchronization deltas.
    StateSync = 4,
    /// Low-latency ephemeral presence / cursor updates.
    Presence = 5,
    /// Lossless request/reply RPC lane (opaque payload owned by framework adapters).
    Rpc = 6,
    /// Lossless server-push lane (opaque payload owned by framework adapters).
    Push = 7,
}

/// Frame message kind discriminator for `NvWireFrame` v2.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum NvWireKind {
    /// Client-to-server handshake carrying schema version, capabilities, and Bearer token.
    Hello = 1,
    /// Server-to-client handshake confirmation carrying session ID and negotiated capabilities.
    HelloAck = 2,
    /// Server-to-client handshake rejection with reason code and detail message.
    Reject = 3,
    /// Complete `NV02` full scene keyframe (protected by the trailing `XXH64` checksum).
    SceneKeyframe = 4,
    /// Direct incremental `NV02` frame batch (zero reverse-parsing).
    CommandDelta = 5,
    /// Raw binary `EventRing` (`NvEventBatch`) sent upstream from client to host.
    EventBatch = 8,
    /// `NvCrdtDelta` binary state synchronization delta.
    CrdtDelta = 9,
    /// Low-latency ephemeral presence / cursor payload (RFC 9221 datagram friendly).
    Presence = 10,
    /// Tier-1 live hot-patch payload.
    HotPatch = 11,
    /// Keepalive / latency probe request.
    Ping = 12,
    /// Keepalive / latency probe reply echoing the `Ping` payload.
    Pong = 13,
    /// Client request asking the server to emit a fresh `SceneKeyframe`.
    KeyframeRequest = 14,
    /// Graceful session shutdown notice.
    Bye = 15,
    /// Opaque request/reply RPC payload (sub-protocol owned by framework adapters).
    Rpc = 16,
    /// Opaque server-push payload (sub-protocol owned by framework adapters).
    Push = 17,
    /// Client -> host scene-commit acknowledgement carrying `(acked_sequence: u32, status: u8)`.
    FrameAck = 18,
    /// Server -> client dispatch outcome for a peer's `EventBatch` carrying
    /// `(event_sequence: u32 LE, dispatch_flags: u32 LE)` (`DispatchResult` bits).
    DispatchOutcome = 19,
    /// Client -> server `NvHostEventBatch` carrying the `SERVICE_WINDOW` state the thin client's
    /// rendering host reported (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`, safe-area and keyboard
    /// insets). Latest wins: the client sends the current state when a session starts and again
    /// whenever it changes, and the server hands it to its app like a local host would.
    HostEvents = 20,
}

/// Fixed payload length of [`NvWireKind::FrameAck`] (`u32 LE acked_sequence` + `u8 status`).
pub const FRAME_ACK_PAYLOAD_LEN: usize = 5;

/// Total wire frame length of an XXH64-checksummed [`NvWireKind::FrameAck`] frame (`16 + 5 + 8`).
pub const FRAME_ACK_WIRE_LEN: usize =
    NV_WIRE_HEADER_SIZE + FRAME_ACK_PAYLOAD_LEN + NV_WIRE_TRAILER_SIZE;

/// [`NvWireKind::FrameAck`] status: remote frame decoded, laid out, and reconciled by host.
pub const FRAME_ACK_STATUS_APPLIED: u8 = 0;

/// [`NvWireKind::FrameAck`] status: remote frame failed decode and triggered keyframe resync.
pub const FRAME_ACK_STATUS_DECODE_ERROR: u8 = 1;

/// Encodes a [`NvWireKind::FrameAck`] payload into a fixed 5-byte array (zero heap allocs).
#[inline]
pub const fn encode_frame_ack_payload(acked_sequence: u32, status: u8) -> [u8; FRAME_ACK_PAYLOAD_LEN] {
    let seq = acked_sequence.to_le_bytes();
    [seq[0], seq[1], seq[2], seq[3], status]
}

/// Encodes a complete XXH64-checksummed [`NvWireKind::FrameAck`] wire frame onto the stack
/// (`FRAME_ACK_WIRE_LEN` bytes, zero heap allocations).
#[inline]
pub fn encode_frame_ack_frame(
    sequence: u32,
    acked_sequence: u32,
    status: u8,
) -> Result<[u8; FRAME_ACK_WIRE_LEN], NvWireError> {
    if status > FRAME_ACK_STATUS_DECODE_ERROR {
        return Err(NvWireError::InvalidPayload("invalid FrameAck status"));
    }
    let payload = encode_frame_ack_payload(acked_sequence, status);
    let header = NvWireHeader {
        channel: NvWireChannel::Control,
        kind: NvWireKind::FrameAck,
        flags: NV_WIRE_FLAG_XXH64,
        sequence,
        payload_len: ByteLen(FRAME_ACK_PAYLOAD_LEN as u32),
    };
    let mut buf = [0u8; FRAME_ACK_WIRE_LEN];
    encode_wire_frame_into_slice(header, &payload, &mut buf)?;
    Ok(buf)
}

/// Decodes a [`NvWireKind::FrameAck`] payload into `(acked_sequence, status)`.
#[inline]
pub fn decode_frame_ack_payload(payload: &[u8]) -> Result<(u32, u8), NvWireError> {
    if payload.len() != FRAME_ACK_PAYLOAD_LEN {
        return Err(NvWireError::InvalidPayload(
            "FrameAck payload must be exactly 5 bytes",
        ));
    }
    let mut r = ByteReader::new(payload);
    let seq = r.read_u32()?;
    let status = r.read_u8()?;
    if status > FRAME_ACK_STATUS_DECODE_ERROR {
        return Err(NvWireError::InvalidPayload("invalid FrameAck status"));
    }
    Ok((seq, status))
}

impl NvWireKind {
    /// Default logical channel associated with this frame kind.
    #[inline]
    pub const fn default_channel(self) -> NvWireChannel {
        match self {
            Self::Hello
            | Self::HelloAck
            | Self::Reject
            | Self::Ping
            | Self::Pong
            | Self::KeyframeRequest
            | Self::Bye
            | Self::HotPatch
            | Self::FrameAck
            | Self::DispatchOutcome
            | Self::HostEvents => NvWireChannel::Control,
            Self::SceneKeyframe | Self::CommandDelta => NvWireChannel::UiScene,
            Self::EventBatch => NvWireChannel::InputEvents,
            Self::CrdtDelta => NvWireChannel::StateSync,
            Self::Presence => NvWireChannel::Presence,
            Self::Rpc => NvWireChannel::Rpc,
            Self::Push => NvWireChannel::Push,
        }
    }
}

impl NvWireChannel {
    /// `true` for the lossless `Rpc | Push` lanes that must never share the lossy UI queue.
    #[inline]
    pub const fn is_rpc_lane(self) -> bool {
        matches!(self, Self::Rpc | Self::Push)
    }
}

/// Errors produced while decoding, validating, or building `NvWireFrame` v2 messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvWireError {
    /// Input ended before the required header, payload, or trailer length.
    Truncated {
        /// Minimum number of bytes required.
        expected: usize,
        /// Actual number of bytes provided.
        actual: usize,
    },
    /// First two bytes did not match [`NV_WIRE_MAGIC`].
    InvalidMagic([u8; 2]),
    /// Wire protocol version byte did not match [`NV_WIRE_VERSION`].
    UnsupportedVersion(u8),
    /// Unknown channel byte in the header.
    UnknownChannel(u8),
    /// Unknown message kind byte in the header.
    UnknownKind(u8),
    /// Reserved 16-bit header field was non-zero.
    NonZeroReserved(u16),
    /// Frame payload exceeded the configured `max_frame_bytes` or [`MAX_WIRE_FRAME_BYTES`].
    FrameTooLarge {
        /// Observed payload length in bytes.
        len: usize,
        /// Maximum permitted payload length in bytes.
        max: usize,
    },
    /// Trailing `XXH64` checksum did not match the header + payload bytes.
    ChecksumMismatch {
        /// Expected digest read from the trailer.
        expected: u64,
        /// Digest computed over the received header and payload.
        actual: u64,
    },
    /// Unexpected extra bytes followed the end of the frame.
    TrailingBytes(usize),
    /// UTF-8 decoding failed for a string field inside a control payload.
    InvalidUtf8,
    /// Semantic validation failed on a control or handshake payload.
    InvalidPayload(&'static str),
}

impl From<CodecError> for NvWireError {
    #[inline]
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::Truncated { needed, remaining } => Self::Truncated {
                expected: needed,
                actual: remaining,
            },
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            CodecError::NonZeroReserved(v) => Self::NonZeroReserved(v as u16),
            CodecError::BadMagic => Self::InvalidPayload("invalid wire magic"),
            CodecError::BadVersion(_) => Self::InvalidPayload("unsupported wire version"),
            CodecError::BadEnum { .. } => Self::InvalidPayload("invalid wire enum tag"),
            CodecError::BadBool(_) => Self::InvalidPayload("invalid wire bool byte"),
            CodecError::LenOverflow { len, max } => Self::FrameTooLarge { len, max },
            CodecError::DepthExceeded { .. } => Self::InvalidPayload("wire nesting depth exceeded"),
        }
    }
}

impl fmt::Display for NvWireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { expected, actual } => {
                write!(f, "NvWireFrame truncated: expected at least {expected}B, got {actual}B")
            }
            Self::InvalidMagic(m) => write!(f, "NvWireFrame invalid magic: {m:02x?}"),
            Self::UnsupportedVersion(v) => write!(f, "NvWireFrame unsupported version: {v}"),
            Self::UnknownChannel(c) => write!(f, "NvWireFrame unknown channel: {c}"),
            Self::UnknownKind(k) => write!(f, "NvWireFrame unknown kind: {k}"),
            Self::NonZeroReserved(r) => write!(f, "NvWireFrame reserved field must be 0, got {r}"),
            Self::FrameTooLarge { len, max } => {
                write!(f, "NvWireFrame payload {len}B exceeds max_frame_bytes ({max}B)")
            }
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "NvWireFrame XXH64 checksum mismatch: expected 0x{expected:016x}, got 0x{actual:016x}"
            ),
            Self::TrailingBytes(n) => write!(f, "NvWireFrame has {n} unexpected trailing bytes"),
            Self::InvalidUtf8 => write!(f, "NvWireFrame payload contains invalid UTF-8"),
            Self::InvalidPayload(msg) => write!(f, "NvWireFrame invalid payload: {msg}"),
        }
    }
}

impl std::error::Error for NvWireError {}

/// Decoded 16-byte fixed little-endian `NvWireFrame` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvWireHeader {
    /// Logical channel carrying this frame.
    pub channel: NvWireChannel,
    /// Message kind discriminator.
    pub kind: NvWireKind,
    /// Header flag bitmask (`NV_WIRE_FLAG_*`).
    pub flags: u8,
    /// Monotonic per-direction frame sequence number.
    pub sequence: u32,
    /// Payload length in bytes (excluding the 16-byte header and optional 8-byte trailer).
    pub payload_len: ByteLen,
}

impl NvWireHeader {
    /// Returns `true` if [`NV_WIRE_FLAG_XXH64`] is set and an 8-byte trailer follows the payload.
    #[inline]
    pub const fn has_xxh64(&self) -> bool {
        (self.flags & NV_WIRE_FLAG_XXH64) != 0
    }

    /// Returns `true` if [`NV_WIRE_FLAG_DATAGRAM`] is set (intended for unreliable datagrams).
    #[inline]
    pub const fn is_datagram(&self) -> bool {
        (self.flags & NV_WIRE_FLAG_DATAGRAM) != 0
    }

    /// Total wire byte length (header + payload + optional 8-byte `XXH64` trailer).
    #[inline]
    pub const fn total_wire_len(&self) -> usize {
        NV_WIRE_HEADER_SIZE
            + self.payload_len.as_usize()
            + if self.has_xxh64() {
                NV_WIRE_TRAILER_SIZE
            } else {
                0
            }
    }

    #[inline]
    fn write_to_sink<S: ByteSink>(&self, w: &mut S) -> Result<(), CodecError> {
        w.put_raw(&NV_WIRE_MAGIC)?;
        w.put_u8(NV_WIRE_VERSION)?;
        w.put_u8(self.channel as u8)?;
        w.put_u8(self.kind as u8)?;
        w.put_u8(self.flags)?;
        w.put_zeroes(2)?;
        w.put_u32(self.sequence)?;
        w.put_u32(self.payload_len.raw())
    }

    /// Serializes the 16-byte little-endian header with zero heap allocation.
    #[inline]
    pub fn to_bytes(&self) -> [u8; NV_WIRE_HEADER_SIZE] {
        write_fixed::<NV_WIRE_HEADER_SIZE>(|w| self.write_to_sink(w))
    }

    /// Parses and validates a 16-byte header BEFORE any payload allocation.
    pub fn decode(bytes: &[u8], max_frame_bytes: usize) -> Result<Self, NvWireError> {
        if bytes.len() < NV_WIRE_HEADER_SIZE {
            return Err(NvWireError::Truncated {
                expected: NV_WIRE_HEADER_SIZE,
                actual: bytes.len(),
            });
        }
        let mut r = ByteReader::new(bytes);
        let magic = r.read_array::<2>()?;
        if magic != NV_WIRE_MAGIC {
            return Err(NvWireError::InvalidMagic(magic));
        }
        let version = r.read_u8()?;
        if version != NV_WIRE_VERSION {
            return Err(NvWireError::UnsupportedVersion(version));
        }
        let raw_channel = r.read_u8()?;
        let channel =
            NvWireChannel::from_repr(raw_channel).ok_or(NvWireError::UnknownChannel(raw_channel))?;
        let raw_kind = r.read_u8()?;
        let kind = NvWireKind::from_repr(raw_kind).ok_or(NvWireError::UnknownKind(raw_kind))?;
        let flags = r.read_u8()?;
        let reserved = r.read_u16()?;
        if reserved != 0 {
            return Err(NvWireError::NonZeroReserved(reserved));
        }
        let sequence = r.read_u32()?;
        let payload_len = r.read_u32()?;
        let effective_max = max_frame_bytes.min(MAX_WIRE_FRAME_BYTES);
        if (payload_len as usize) > effective_max {
            return Err(NvWireError::FrameTooLarge {
                len: payload_len as usize,
                max: effective_max,
            });
        }
        Ok(Self {
            channel,
            kind,
            flags,
            sequence,
            payload_len: ByteLen(payload_len),
        })
    }
}

/// Zero-copy borrowed view of one validated `NvWireFrame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvWireFrameRef<'a> {
    /// Validated 16-byte wire header.
    pub header: NvWireHeader,
    /// Borrowed slice referencing the frame's raw payload bytes.
    pub payload: &'a [u8],
}

impl<'a> NvWireFrameRef<'a> {
    /// Decodes and validates a single complete wire frame from `bytes`.
    pub fn decode(bytes: &'a [u8], max_frame_bytes: usize) -> Result<Self, NvWireError> {
        let header = NvWireHeader::decode(bytes, max_frame_bytes)?;
        let expected_total = header.total_wire_len();
        if bytes.len() < expected_total {
            return Err(NvWireError::Truncated {
                expected: expected_total,
                actual: bytes.len(),
            });
        }
        if bytes.len() > expected_total {
            return Err(NvWireError::TrailingBytes(bytes.len() - expected_total));
        }
        let payload_end = NV_WIRE_HEADER_SIZE + header.payload_len.as_usize();
        if header.has_xxh64() {
            let expected = ByteReader::new(&bytes[payload_end..]).read_u64()?;
            let actual = xxh64(&bytes[..payload_end], NV_WIRE_XXH64_SEED);
            if actual != expected {
                return Err(NvWireError::ChecksumMismatch { expected, actual });
            }
        }
        Ok(Self {
            header,
            payload: &bytes[NV_WIRE_HEADER_SIZE..payload_end],
        })
    }

    /// Clones the borrowed payload into an owned [`NvWireFrame`].
    pub fn to_owned(&self) -> NvWireFrame {
        NvWireFrame {
            channel: self.header.channel,
            kind: self.header.kind,
            flags: self.header.flags,
            sequence: self.header.sequence,
            payload: self.payload.to_vec(),
        }
    }
}

/// Owned `NvWireFrame` v2 packet ready to encode onto QUIC streams, WebTransport, or WSS.
///
/// # Examples
///
/// ```rust
/// use nativeview_wire_core::{NvWireFrame, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES};
///
/// let encoded = NvWireFrame::new(NvWireKind::Ping, 42, b"echo".to_vec())
///     .encode()
///     .unwrap();
/// let decoded = NvWireFrame::decode(&encoded, DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
/// assert_eq!(decoded.sequence, 42);
/// assert_eq!(decoded.payload, b"echo");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvWireFrame {
    /// Logical channel carrying this frame.
    pub channel: NvWireChannel,
    /// Message kind discriminator.
    pub kind: NvWireKind,
    /// Header flag bitmask (`NV_WIRE_FLAG_*`).
    pub flags: u8,
    /// Monotonic per-direction frame sequence number.
    pub sequence: u32,
    /// Owned frame payload bytes.
    pub payload: Vec<u8>,
}

impl NvWireFrame {
    /// Creates a new frame on `kind.default_channel()` with `XXH64` enabled by default
    /// (including `SceneKeyframe` `NV02` keyframes).
    pub fn new(kind: NvWireKind, sequence: u32, payload: Vec<u8>) -> Self {
        Self {
            channel: kind.default_channel(),
            kind,
            flags: NV_WIRE_FLAG_XXH64,
            sequence,
            payload,
        }
    }

    /// Overrides the logical [`NvWireChannel`] for this frame.
    pub fn with_channel(mut self, channel: NvWireChannel) -> Self {
        self.channel = channel;
        self
    }

    /// Enables or disables the trailing 8-byte `XXH64` integrity checksum flag.
    pub fn with_xxh64(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= NV_WIRE_FLAG_XXH64;
        } else {
            self.flags &= !NV_WIRE_FLAG_XXH64;
        }
        self
    }

    /// Enables or disables [`NV_WIRE_FLAG_DATAGRAM`] for RFC 9221 datagram delivery.
    pub fn with_datagram(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= NV_WIRE_FLAG_DATAGRAM;
        } else {
            self.flags &= !NV_WIRE_FLAG_DATAGRAM;
        }
        self
    }

    /// Builds a validated [`NvWireHeader`] for this frame's current metadata and payload length.
    pub fn header(&self) -> Result<NvWireHeader, NvWireError> {
        let payload_len = u32::try_from(self.payload.len()).map_err(|_| {
            NvWireError::FrameTooLarge {
                len: self.payload.len(),
                max: MAX_WIRE_FRAME_BYTES,
            }
        })?;
        if self.payload.len() > MAX_WIRE_FRAME_BYTES {
            return Err(NvWireError::FrameTooLarge {
                len: self.payload.len(),
                max: MAX_WIRE_FRAME_BYTES,
            });
        }
        Ok(NvWireHeader {
            channel: self.channel,
            kind: self.kind,
            flags: self.flags,
            sequence: self.sequence,
            payload_len: ByteLen(payload_len),
        })
    }

    /// Encodes the complete frame into a new byte vector.
    pub fn encode(&self) -> Result<Vec<u8>, NvWireError> {
        let header = self.header()?;
        let mut out = Vec::with_capacity(header.total_wire_len());
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// Encodes the complete frame into `out` (clearing `out` first).
    pub fn encode_into(&self, out: &mut Vec<u8>) -> Result<(), NvWireError> {
        let header = self.header()?;
        let _ = encode_wire_frame_into_vec(header, &self.payload, out)?;
        Ok(())
    }

    /// Decodes a complete wire frame into an owned `NvWireFrame`.
    pub fn decode(bytes: &[u8], max_frame_bytes: usize) -> Result<Self, NvWireError> {
        Ok(NvWireFrameRef::decode(bytes, max_frame_bytes)?.to_owned())
    }
}

/// Encodes one `NvWireFrame` v2 header + `payload` (+ optional `XXH64` trailer) directly into
/// caller-owned `dst` with **0 heap allocations**. Returns the total wire length written.
pub fn encode_wire_frame_into_slice(
    header: NvWireHeader,
    payload: &[u8],
    dst: &mut [u8],
) -> Result<usize, NvWireError> {
    if payload.len() != header.payload_len.as_usize() {
        return Err(NvWireError::InvalidPayload(
            "wire header payload_len mismatch",
        ));
    }
    if payload.len() > MAX_WIRE_FRAME_BYTES {
        return Err(NvWireError::FrameTooLarge {
            len: payload.len(),
            max: MAX_WIRE_FRAME_BYTES,
        });
    }
    let total = header.total_wire_len();
    if dst.len() < total {
        return Err(NvWireError::Truncated {
            expected: total,
            actual: dst.len(),
        });
    }
    let payload_end = NV_WIRE_HEADER_SIZE + payload.len();
    {
        let mut w = SliceWriter::new(&mut dst[..payload_end]);
        header.write_to_sink(&mut w)?;
        w.write_raw(payload)?;
        w.finish()?;
    }
    if header.has_xxh64() {
        let digest = xxh64(&dst[..payload_end], NV_WIRE_XXH64_SEED);
        dst[payload_end..total].copy_from_slice(&digest.to_le_bytes());
    }
    Ok(total)
}

/// Encodes one `NvWireFrame` v2 header + `payload` (+ optional `XXH64` trailer) into `out`
/// (clearing `out` first; **0 heap allocations** when `out` already has sufficient capacity).
pub fn encode_wire_frame_into_vec(
    header: NvWireHeader,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<usize, NvWireError> {
    if payload.len() != header.payload_len.as_usize() {
        return Err(NvWireError::InvalidPayload(
            "wire header payload_len mismatch",
        ));
    }
    if payload.len() > MAX_WIRE_FRAME_BYTES {
        return Err(NvWireError::FrameTooLarge {
            len: payload.len(),
            max: MAX_WIRE_FRAME_BYTES,
        });
    }
    let total = header.total_wire_len();
    out.clear();
    ByteWriter::with_buf(out, |w| -> Result<(), CodecError> {
        w.reserve(total);
        header.write_to_sink(w)?;
        w.write_raw(payload);
        if header.has_xxh64() {
            let digest = xxh64(w.as_slice(), NV_WIRE_XXH64_SEED);
            w.write_u64(digest);
        }
        Ok(())
    })?;
    Ok(total)
}
