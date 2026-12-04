//! Unified async stream helpers for reading & writing `NvWireFrame` v2 messages on QUIC
//! streams, HTTP/3 WebTransport streams, and WebSocket binary messages with pre-allocation bounds.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use nativeview_wire_core::{
    NvWireFrame, NvWireHeader, NV_WIRE_HEADER_SIZE, NV_WIRE_TRAILER_SIZE,
};

use crate::NvWireTransportError;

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
    let trailer_len = if header.has_xxh64() {
        NV_WIRE_TRAILER_SIZE
    } else {
        0
    };
    let total_len = NV_WIRE_HEADER_SIZE + header.payload_len as usize + trailer_len;
    let mut full = vec![0u8; total_len];
    full[..NV_WIRE_HEADER_SIZE].copy_from_slice(&header_bytes);
    if total_len > NV_WIRE_HEADER_SIZE {
        reader
            .read_exact(&mut full[NV_WIRE_HEADER_SIZE..])
            .await
            .map_err(|e| NvWireTransportError::Io(e.to_string()))?;
    }

    let frame = NvWireFrame::decode(&full, max_frame_bytes)?;
    Ok(Some(frame))
}
