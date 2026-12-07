//! Bounded zero-copy fast-path stream deframer for `NvWireFrame` v2 over WebTransport bidi
//! byte streams (matching `nativeview-wire/src/framing.rs` self-delimiting wire framing).

use nativeview_wire_core::{
    NvWireHeader, DEFAULT_MAX_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES, NV_WIRE_HEADER_SIZE,
};

use crate::config::WebSyncError;

/// Incremental bounded `NvWireFrame` v2 deframer for byte-oriented streams (WebTransport).
///
/// Enforces `max_frame_bytes` from the 16-byte header BEFORE copying full payloads: the internal
/// carry buffer stores at most ONE incomplete straddling frame. Once that frame completes, all
/// remaining coalesced frames in `chunk` dispatch directly via the zero-copy fast path.
#[derive(Debug)]
pub struct WireStreamDeframer {
    max_frame_bytes: usize,
    buf: Vec<u8>,
}

impl WireStreamDeframer {
    /// Creates a deframer enforcing an upper bound of `max_frame_bytes` per wire frame.
    pub fn new(max_frame_bytes: usize) -> Self {
        let cap = max_frame_bytes.min(MAX_WIRE_FRAME_BYTES);
        Self {
            max_frame_bytes: cap,
            buf: Vec::with_capacity(2048),
        }
    }

    /// Returns the number of partial-frame carry bytes currently buffered.
    #[inline]
    pub fn buffered_len(&self) -> usize {
        self.buf.len()
    }

    /// Clears any carried partial-frame bytes without releasing buffer capacity.
    #[inline]
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    /// Feeds one byte chunk from a stream reader and invokes `on_frame` for each complete
    /// validated wire frame slice in arrival order. Returns the number of frames dispatched.
    pub fn push_chunk(
        &mut self,
        chunk: &[u8],
        mut on_frame: impl FnMut(&[u8]) -> Result<(), WebSyncError>,
    ) -> Result<usize, WebSyncError> {
        if chunk.is_empty() {
            return Ok(0);
        }
        let mut dispatched = 0usize;
        let mut off = 0usize;

        // Slow path: complete the single carried partial frame with header-first validation
        // BEFORE copying payload bytes, then drop straight into the zero-copy fast path.
        if !self.buf.is_empty() {
            if self.buf.len() < NV_WIRE_HEADER_SIZE {
                let need_hdr = (NV_WIRE_HEADER_SIZE - self.buf.len()).min(chunk.len());
                self.buf.extend_from_slice(&chunk[..need_hdr]);
                off = need_hdr;
                if self.buf.len() < NV_WIRE_HEADER_SIZE {
                    return Ok(0);
                }
            }
            let hdr = NvWireHeader::decode(&self.buf, self.max_frame_bytes)?;
            let total = hdr.total_wire_len();
            let rem_needed = total.saturating_sub(self.buf.len());
            let avail = chunk.len() - off;
            if avail < rem_needed {
                self.buf.extend_from_slice(&chunk[off..]);
                return Ok(0);
            }
            self.buf.extend_from_slice(&chunk[off..off + rem_needed]);
            off += rem_needed;
            let res = on_frame(&self.buf[..total]);
            self.buf.clear();
            res?;
            dispatched += 1;
        }

        // Zero-copy fast path for all complete frames remaining in `chunk[off..]`.
        while chunk.len() - off >= NV_WIRE_HEADER_SIZE {
            let hdr = NvWireHeader::decode(&chunk[off..], self.max_frame_bytes)?;
            let total = hdr.total_wire_len();
            if chunk.len() - off < total {
                break;
            }
            on_frame(&chunk[off..off + total])?;
            off += total;
            dispatched += 1;
        }

        // Any leftover bytes are guaranteed strictly smaller than one validated frame (or < 16B).
        if off < chunk.len() {
            self.buf.extend_from_slice(&chunk[off..]);
        }
        Ok(dispatched)
    }
}

impl Default for WireStreamDeframer {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_WIRE_FRAME_BYTES)
    }
}
