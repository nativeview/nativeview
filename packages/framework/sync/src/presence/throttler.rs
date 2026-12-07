//! Client-side zero-allocation 20–30 Hz presence coalescer & idle heartbeat scheduler.

use nativeview_codec::{canonical_f32_bits, CANONICAL_F32_NAN_BITS};
use nativeview_interop::crdt::PeerId;

use super::{DEFAULT_PRESENCE_HEARTBEAT_MS, DEFAULT_PRESENCE_INTERVAL_MS};
use crate::error::SyncError;
use crate::handles::RoomId;
use crate::wire::{
    encode_single_presence_into, PresenceEntryHeader, PresenceEntryRef, PresenceOp,
    MAX_PRESENCE_PAYLOAD_BYTES, PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META,
    PRESENCE_FLAG_LEAVING,
};

/// Client-side zero-allocation 20–30 Hz presence coalescer & idle heartbeat scheduler.
#[derive(Debug, Clone)]
pub struct PresenceThrottler {
    custom_buf: [u8; MAX_PRESENCE_PAYLOAD_BYTES],
    custom_len: u16,
    max_meta_bytes: u16,
    cursor_x_bits: u32,
    cursor_y_bits: u32,
    flags: u16,
    seq: u32,
    interval_ms: u64,
    heartbeat_ms: u64,
    last_flush_ms: u64,
    has_flushed: bool,
    configured: bool,
    dirty: bool,
    immediate_flush: bool,
}

impl PresenceThrottler {
    /// Creates a coalescer flushing dirty pointer/meta updates at `interval_ms` (`33 ms` = 30 Hz)
    /// and sending keepalive heartbeats at `heartbeat_ms` (`5_000 ms`).
    #[inline]
    pub const fn new(interval_ms: u64, heartbeat_ms: u64) -> Self {
        Self {
            custom_buf: [0u8; MAX_PRESENCE_PAYLOAD_BYTES],
            custom_len: 0,
            max_meta_bytes: MAX_PRESENCE_PAYLOAD_BYTES as u16,
            cursor_x_bits: CANONICAL_F32_NAN_BITS,
            cursor_y_bits: CANONICAL_F32_NAN_BITS,
            flags: 0,
            seq: 0,
            interval_ms,
            heartbeat_ms,
            last_flush_ms: 0,
            has_flushed: false,
            configured: false,
            dirty: false,
            immediate_flush: false,
        }
    }

    /// Sets the minimum interval in milliseconds between coalesced presence flushes.
    #[inline]
    pub const fn set_interval_ms(&mut self, interval_ms: u64) {
        self.interval_ms = if interval_ms == 0 { 1 } else { interval_ms };
    }

    /// Configures the room-negotiated maximum metadata byte length (`<= MAX_PRESENCE_PAYLOAD_BYTES`).
    /// If existing buffered metadata exceeds the new cap, clears metadata so subsequent flushes
    /// stay compliant with the room's policy.
    #[inline]
    pub const fn set_max_meta_bytes(&mut self, max_bytes: u16) {
        let cap = if (max_bytes as usize) > MAX_PRESENCE_PAYLOAD_BYTES {
            MAX_PRESENCE_PAYLOAD_BYTES as u16
        } else {
            max_bytes
        };
        self.max_meta_bytes = cap;
        if self.custom_len > cap {
            self.custom_len = 0;
            self.flags &= !PRESENCE_FLAG_HAS_META;
            self.dirty = true;
        }
    }

    /// Returns the currently configured maximum metadata payload size in bytes.
    #[inline]
    pub const fn max_meta_bytes(&self) -> u16 {
        self.max_meta_bytes
    }

    /// Updates cursor coordinates in place with 0 heap allocations.
    #[inline]
    pub fn set_cursor(&mut self, x: f32, y: f32) {
        let xb = canonical_f32_bits(x);
        let yb = canonical_f32_bits(y);
        let was_leaving = (self.flags & PRESENCE_FLAG_LEAVING) != 0;
        let had_cursor = (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0;
        self.configured = true;
        if was_leaving || !had_cursor || self.cursor_x_bits != xb || self.cursor_y_bits != yb {
            self.cursor_x_bits = xb;
            self.cursor_y_bits = yb;
            self.flags = (self.flags & !PRESENCE_FLAG_LEAVING) | PRESENCE_FLAG_HAS_CURSOR;
            self.dirty = true;
        }
    }

    /// Clears cursor coordinates (e.g. pointer left canvas) and schedules immediate flush.
    #[inline]
    pub fn clear_cursor(&mut self) {
        if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            self.cursor_x_bits = CANONICAL_F32_NAN_BITS;
            self.cursor_y_bits = CANONICAL_F32_NAN_BITS;
            self.flags &= !PRESENCE_FLAG_HAS_CURSOR;
            self.dirty = true;
            self.immediate_flush = true;
        }
    }

    /// Copies bounded custom metadata (`<= max_meta_bytes`) into the inline stack buffer (0 heap allocs).
    pub fn set_meta(&mut self, meta: &[u8]) -> Result<(), SyncError> {
        let max_len = usize::from(self.max_meta_bytes);
        if meta.len() > max_len {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_meta",
                len: meta.len(),
                max: max_len,
            });
        }
        let cur_len = usize::from(self.custom_len);
        let was_leaving = (self.flags & PRESENCE_FLAG_LEAVING) != 0;
        let first_config = !self.configured;
        self.configured = true;
        if was_leaving || first_config || cur_len != meta.len() || &self.custom_buf[..cur_len] != meta
        {
            self.custom_buf[..meta.len()].copy_from_slice(meta);
            self.custom_len = meta.len() as u16;
            if meta.is_empty() {
                self.flags &= !PRESENCE_FLAG_HAS_META;
            } else {
                self.flags |= PRESENCE_FLAG_HAS_META;
            }
            self.flags &= !PRESENCE_FLAG_LEAVING;
            self.dirty = true;
        }
        Ok(())
    }

    /// Marks the peer as leaving and forces an immediate flush on the next poll.
    #[inline]
    pub fn mark_leaving(&mut self) {
        self.flags |= PRESENCE_FLAG_LEAVING;
        self.dirty = true;
        self.immediate_flush = true;
    }

    /// Clears local cursor & metadata and forces an immediate reliable `PeerLeft` flush (used when
    /// the last local `use_presence` hook unmounts).
    #[inline]
    pub fn clear_and_leave(&mut self) {
        self.cursor_x_bits = CANONICAL_F32_NAN_BITS;
        self.cursor_y_bits = CANONICAL_F32_NAN_BITS;
        self.custom_len = 0;
        self.configured = false;
        self.flags = PRESENCE_FLAG_LEAVING;
        self.dirty = true;
        self.immediate_flush = true;
    }

    /// Clears `PRESENCE_FLAG_LEAVING` on `JoinAck` / reconnect and marks local presence for
    /// immediate re-announcement when the local peer has active presence state.
    #[inline]
    pub fn reset_for_join(&mut self) {
        self.flags &= !PRESENCE_FLAG_LEAVING;
        self.has_flushed = false;
        if self.configured
            || (self.flags & (PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META)) != 0
        {
            self.dirty = true;
            self.immediate_flush = true;
        } else {
            self.dirty = false;
            self.immediate_flush = false;
        }
    }

    /// Returns `true` iff `PRESENCE_FLAG_LEAVING` is active (pending `PeerLeft` flush).
    #[inline]
    pub const fn is_leaving(&self) -> bool {
        (self.flags & PRESENCE_FLAG_LEAVING) != 0
    }

    /// Polls whether a presence frame should be emitted at `now_ms`, encoding directly into
    /// caller-owned `dst` via `SliceWriter` (**0 heap allocations**).
    pub fn poll_flush_into(
        &mut self,
        room_id: RoomId,
        peer_id: PeerId,
        now_ms: u64,
        dst: &mut [u8],
    ) -> Result<Option<usize>, SyncError> {
        let elapsed = now_ms.saturating_sub(self.last_flush_ms);
        let is_leaving = (self.flags & PRESENCE_FLAG_LEAVING) != 0;
        let due_dirty = self.dirty && (!self.has_flushed || elapsed >= self.interval_ms);
        let due_heartbeat = !is_leaving
            && !self.dirty
            && self.has_flushed
            && self.heartbeat_ms > 0
            && elapsed >= self.heartbeat_ms;
        if !(self.immediate_flush || due_dirty || due_heartbeat) {
            return Ok(None);
        }

        let next_seq = self.seq.wrapping_add(1);
        let meta = &self.custom_buf[..usize::from(self.custom_len)];
        let op = if is_leaving {
            PresenceOp::PeerLeft
        } else {
            PresenceOp::Update
        };
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id,
                seq: next_seq,
                cursor_x_bits: self.cursor_x_bits,
                cursor_y_bits: self.cursor_y_bits,
                flags: self.flags,
                meta_len: self.custom_len,
            },
            meta,
        };
        let written = encode_single_presence_into(room_id, op, now_ms as u32, entry, dst)?;
        self.seq = next_seq;
        self.last_flush_ms = now_ms;
        self.has_flushed = true;
        self.dirty = false;
        self.immediate_flush = false;
        Ok(Some(written))
    }
}

impl Default for PresenceThrottler {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_PRESENCE_INTERVAL_MS, DEFAULT_PRESENCE_HEARTBEAT_MS)
    }
}
