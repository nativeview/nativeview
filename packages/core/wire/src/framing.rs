//! Unified async stream helpers for reading & writing `NvWireFrame` v2 messages on QUIC
//! streams, HTTP/3 WebTransport streams, and WebSocket binary messages with pre-allocation bounds.

use bytes::Bytes;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use nativeview_wire_core::{
    encode_wire_frame_into_vec, ByteLen, NvWireChannel, NvWireError, NvWireFrame, NvWireFrameRef,
    NvWireHeader, NvWireKind, MAX_WIRE_FRAME_BYTES, NV_WIRE_HEADER_SIZE, NV_WIRE_TRAILER_SIZE,
};

use crate::NvWireTransportError;

/// Validates `(channel, kind, flags, sequence, payload.len())` into an [`NvWireHeader`] without
/// allocating.
#[inline]
pub fn build_wire_header(
    channel: NvWireChannel,
    kind: NvWireKind,
    flags: u8,
    sequence: u32,
    payload_len: usize,
) -> Result<NvWireHeader, NvWireTransportError> {
    let len_u32 = u32::try_from(payload_len).map_err(|_| NvWireError::FrameTooLarge {
        len: payload_len,
        max: MAX_WIRE_FRAME_BYTES,
    })?;
    if payload_len > MAX_WIRE_FRAME_BYTES {
        return Err(NvWireError::FrameTooLarge {
            len: payload_len,
            max: MAX_WIRE_FRAME_BYTES,
        }
        .into());
    }
    Ok(NvWireHeader {
        channel,
        kind,
        flags,
        sequence,
        payload_len: ByteLen(len_u32),
    })
}

/// Encodes `(header, payload)` directly into one right-sized [`Bytes`] buffer with **0
/// intermediate `Vec<u8>` allocations** (single copy from `payload` into wire bytes).
#[inline]
pub fn encode_wire_frame_bytes(
    header: NvWireHeader,
    payload: &[u8],
) -> Result<Bytes, NvWireTransportError> {
    let mut out = Vec::with_capacity(header.total_wire_len());
    encode_wire_frame_into_vec(header, payload, &mut out)?;
    Ok(Bytes::from(out))
}

/// Validates header metadata and encodes `payload` directly into one [`Bytes`] buffer (1 alloc,
/// 1 copy, 0 intermediate `NvWireFrame` / `Vec<u8>`).
#[inline]
pub fn encode_wire_frame_parts(
    channel: NvWireChannel,
    kind: NvWireKind,
    flags: u8,
    sequence: u32,
    payload: &[u8],
) -> Result<Bytes, NvWireTransportError> {
    let header = build_wire_header(channel, kind, flags, sequence, payload.len())?;
    encode_wire_frame_bytes(header, payload)
}

/// Writes one `NvWireFrame` to an async stream (`quinn::SendStream` or `web_transport_quinn::SendStream`).
pub async fn write_stream_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &NvWireFrame,
) -> Result<usize, NvWireTransportError> {
    let encoded = frame.encode()?;
    writer
        .write_all(&encoded)
        .await
        .map_err(|e| NvWireTransportError::Io(e.to_string()))?;
    Ok(encoded.len())
}

/// Writes pre-encoded `NvWireFrame` bytes to an async stream.
pub async fn write_stream_raw<W: AsyncWrite + Unpin>(
    writer: &mut W,
    encoded: &[u8],
) -> Result<(), NvWireTransportError> {
    writer
        .write_all(encoded)
        .await
        .map_err(|e| NvWireTransportError::Io(e.to_string()))
}

/// Reads one `NvWireFrame` from an async stream, enforcing `max_frame_bytes` BEFORE allocating
/// the payload buffer. Returns `Ok(None)` on clean EOF.
pub async fn read_stream_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_frame_bytes: usize,
) -> Result<Option<NvWireFrame>, NvWireTransportError> {
    let mut header_bytes = [0u8; NV_WIRE_HEADER_SIZE];
    match reader.read_exact(&mut header_bytes).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(NvWireTransportError::Io(e.to_string())),
    }

    let header = NvWireHeader::decode(&header_bytes, max_frame_bytes)?;
    let payload_len = header.payload_len.as_usize();
    let trailer_len = if header.has_xxh64() {
        NV_WIRE_TRAILER_SIZE
    } else {
        0
    };
    let total_len = NV_WIRE_HEADER_SIZE + payload_len + trailer_len;

    // Fast path for empty-payload control frames (`Ping`, `Pong`, `Bye`, `KeyframeRequest`):
    // validate entirely on the stack with zero heap allocations.
    if payload_len == 0 {
        let mut stack = [0u8; NV_WIRE_HEADER_SIZE + NV_WIRE_TRAILER_SIZE];
        stack[..NV_WIRE_HEADER_SIZE].copy_from_slice(&header_bytes);
        if trailer_len > 0 {
            reader
                .read_exact(&mut stack[NV_WIRE_HEADER_SIZE..total_len])
                .await
                .map_err(|e| NvWireTransportError::Io(e.to_string()))?;
        }
        let frame_ref = NvWireFrameRef::decode(&stack[..total_len], max_frame_bytes)?;
        let h = frame_ref.header;
        return Ok(Some(NvWireFrame {
            channel: h.channel,
            kind: h.kind,
            flags: h.flags,
            sequence: h.sequence,
            payload: Vec::new(),
        }));
    }

    // Single-allocation decode for non-empty payloads: read into one buffer, validate header and
    // XXH64 checksum zero-copy, then shift the payload in place so `full` becomes `frame.payload`.
    let mut full = vec![0u8; total_len];
    full[..NV_WIRE_HEADER_SIZE].copy_from_slice(&header_bytes);
    reader
        .read_exact(&mut full[NV_WIRE_HEADER_SIZE..])
        .await
        .map_err(|e| NvWireTransportError::Io(e.to_string()))?;

    let frame_ref = NvWireFrameRef::decode(&full, max_frame_bytes)?;
    let h = frame_ref.header;
    full.copy_within(NV_WIRE_HEADER_SIZE..NV_WIRE_HEADER_SIZE + payload_len, 0);
    full.truncate(payload_len);
    Ok(Some(NvWireFrame {
        channel: h.channel,
        kind: h.kind,
        flags: h.flags,
        sequence: h.sequence,
        payload: full,
    }))
}
