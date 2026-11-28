//! Bounded zero-copy fast-path stream deframer for `NveWireFrame` v2 over WebTransport bidi
//! byte streams (matching `nve-wire/src/framing.rs` self-delimiting wire framing).

use nve_wire_core::{
    NveWireError, NveWireHeader, DEFAULT_MAX_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES,
    NVE_WIRE_HEADER_SIZE, NVE_WIRE_TRAILER_SIZE,
};

use crate::config::WebSyncError;

/// Incremental bounded `NveWireFrame` v2 deframer for byte-oriented streams (WebTransport).
///
/// Enforces `max_frame_bytes` from the 16-byte header BEFORE buffering full payloads. When an
/// incoming chunk aligns with complete frames and the internal carry buffer is empty, yields
/// direct borrowed slices into `chunk` with **0 copies and 0 heap allocations**.
#[derive(Debug)]
pub struct WireStreamDeframer {
    max_frame_bytes: usize,
    buf: Vec<u8>,
    read_pos: usize,
}

impl WireStreamDeframer {
    pub fn new(max_frame_bytes: usize) -> Self {
        let cap = max_frame_bytes.min(MAX_WIRE_FRAME_BYTES);
        Self {
            max_frame_bytes: cap,
            buf: Vec::with_capacity(2048),
            read_pos: 0,
        }
    }

    #[inline]
    pub fn buffered_len(&self) -> usize {
        self.buf.len().saturating_sub(self.read_pos)
    }

    #[inline]
    pub fn reset(&mut self) {
        self.buf.clear();
        self.read_pos = 0;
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

        // Zero-copy fast path when carry buffer is empty.
        if self.buffered_len() == 0 {
            let mut off = 0usize;
            while chunk.len() - off >= NVE_WIRE_HEADER_SIZE {
                let hdr = NveWireHeader::decode(&chunk[off..], self.max_frame_bytes)?;
                let total = hdr.total_wire_len();
                if chunk.len() - off < total {
                    break;
                }
                on_frame(&chunk[off..off + total])?;
                off += total;
                dispatched += 1;
            }
            if off < chunk.len() {
                self.append_bounded(&chunk[off..])?;
            }
            return Ok(dispatched);
        }

        // Slow path: reassemble across chunk boundary.
        self.append_bounded(chunk)?;
        while self.buffered_len() >= NVE_WIRE_HEADER_SIZE {
            let unread = &self.buf[self.read_pos..];
            let hdr = NveWireHeader::decode(unread, self.max_frame_bytes)?;
            let total = hdr.total_wire_len();
            if unread.len() < total {
                break;
            }
            let start = self.read_pos;
            let end = start + total;
            self.read_pos = end;
            on_frame(&self.buf[start..end])?;
            dispatched += 1;
        }
        self.compact();
        Ok(dispatched)
    }

    fn append_bounded(&mut self, tail: &[u8]) -> Result<(), WebSyncError> {
        let hard_cap = NVE_WIRE_HEADER_SIZE
            .saturating_add(self.max_frame_bytes)
            .saturating_add(NVE_WIRE_TRAILER_SIZE);
        let needed = self.buffered_len().saturating_add(tail.len());
        if needed > hard_cap {
            // Check header first if present so oversized frames report the exact `FrameTooLarge`.
            if self.buffered_len() >= NVE_WIRE_HEADER_SIZE {
                let _ = NveWireHeader::decode(&self.buf[self.read_pos..], self.max_frame_bytes)?;
            }
            return Err(WebSyncError::Wire(NveWireError::FrameTooLarge {
                len: needed,
                max: self.max_frame_bytes,
            }));
        }
        self.compact();
        self.buf.extend_from_slice(tail);
        Ok(())
    }

    fn compact(&mut self) {
        if self.read_pos == 0 {
            return;
        }
        if self.read_pos >= self.buf.len() {
            self.buf.clear();
            self.read_pos = 0;
        } else if self.read_pos >= 4096 || self.read_pos * 2 >= self.buf.len() {
            let rem = self.buf.len() - self.read_pos;
            self.buf.copy_within(self.read_pos.., 0);
            self.buf.truncate(rem);
            self.read_pos = 0;
        }
    }
}

impl Default for WireStreamDeframer {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_WIRE_FRAME_BYTES)
    }
}
