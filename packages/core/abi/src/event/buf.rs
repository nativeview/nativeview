//! Reusable owned [`EventBatchBuf`] builder sealing all [`ValidatedEvents`] invariants by
//! construction (see `wire.rs` for the `NV0V` v2 binary wire codec).

use crate::id::{ArenaOffset, ByteLen, EventFlags, EventId, NodeId, SurfaceId, TimestampUs};
use crate::table::{TableKey, Word};

use super::validated::{validate_one_event, RawEventRef};
use super::{
    EventEnum, EventValidationError, NvEvent, NvEventBatch, RawEventBytes, ValidatedEvent,
    ValidatedEvents, NV_TABLE_DRAG_DROP, NV_TABLE_GESTURE, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT,
    NV_TABLE_SCROLL,
};

#[inline(always)]
fn is_structured_core_table(table: TableKey) -> bool {
    table == NV_TABLE_INTERACTION
        || table == NV_TABLE_LAYOUT
        || table == NV_TABLE_GESTURE
        || table == NV_TABLE_DRAG_DROP
        || table == NV_TABLE_SCROLL
}

/// Reusable owned batch of uniform 64-byte [`NvEvent`] records + companion byte arena.
///
/// Seals all [`ValidatedEvents`] invariants by construction so [`Self::as_validated`] is O(1)
/// with zero re-scanning and zero allocations across frames after calling [`Self::clear`].
///
/// Every batch fits the `u32` wire limits (`u32::MAX` events, 4 GiB arena): the infallible
/// `push_*` / `extend_*` / `encode_wire` helpers drop each event (or frame) that would exceed them;
/// the `try_*` counterparts report it as [`EventValidationError`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventBatchBuf {
    pub(super) events: Vec<NvEvent>,
    pub(super) bytes: Vec<u8>,
}

impl EventBatchBuf {
    /// Creates an empty reusable event batch buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty event batch buffer pre-allocated for `events` records and `bytes` arena bytes.
    pub fn with_capacity(events: usize, bytes: usize) -> Self {
        Self {
            events: Vec::with_capacity(events),
            bytes: Vec::with_capacity(bytes),
        }
    }

    /// Clears all queued events and arena bytes while preserving heap capacities.
    #[inline]
    pub fn clear(&mut self) {
        self.events.clear();
        self.bytes.clear();
    }

    /// Returns the number of queued [`NvEvent`] records.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when zero events are queued.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Returns the contiguous slice of queued [`NvEvent`] records.
    #[inline(always)]
    pub fn events(&self) -> &[NvEvent] {
        &self.events
    }

    /// Returns the shared trailing byte arena backing all queued events.
    #[inline(always)]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns an O(1) zero-copy [`ValidatedEvents`] view over this sealed batch.
    #[inline(always)]
    pub fn as_validated(&self) -> ValidatedEvents<'_> {
        ValidatedEvents::from_sealed_aligned(&self.events, &self.bytes)
    }

    /// Returns a borrowed C ABI [`NvEventBatch`] view pointing into this buffer.
    #[inline(always)]
    pub fn as_raw_batch(&self) -> NvEventBatch {
        NvEventBatch::from_parts(&self.events, &self.bytes)
    }

    #[inline]
    pub(super) fn check_event_room(&self) -> Result<(), EventValidationError> {
        if self.events.len() >= u32::MAX as usize {
            Err(EventValidationError::EventsLengthOverflow)
        } else {
            Ok(())
        }
    }

    fn try_append_arena(&mut self, data: &[u8]) -> Result<RawEventBytes, EventValidationError> {
        if data.is_empty() {
            return Ok(RawEventBytes::EMPTY);
        }
        let off = u32::try_from(self.bytes.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        let len = u32::try_from(data.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        if off.checked_add(len).is_none() {
            return Err(EventValidationError::BytesLengthOverflow);
        }
        self.bytes.extend_from_slice(data);
        Ok(RawEventBytes::new(ArenaOffset(off), ByteLen(len)))
    }

    /// Validates and pushes `ev` with `len` bytes that `fill` writes straight into the arena (no
    /// staging buffer); the arena is rolled back when validation fails.
    pub(super) fn try_push_raw_in_place(
        &mut self,
        mut ev: NvEvent,
        len: usize,
        fill: impl FnOnce(&mut [u8]),
    ) -> Result<(), EventValidationError> {
        self.check_event_room()?;
        let off = self.bytes.len();
        let overflow = |_| EventValidationError::BytesLengthOverflow;
        let (off32, len32) = (u32::try_from(off).map_err(overflow)?, u32::try_from(len).map_err(overflow)?);
        if off32.checked_add(len32).is_none() {
            return Err(EventValidationError::BytesLengthOverflow);
        }
        self.bytes.resize(off + len, 0);
        fill(&mut self.bytes[off..]);
        ev.bytes = RawEventBytes::new(ArenaOffset::ZERO, ByteLen(len32));
        if let Err(e) = validate_one_event(self.events.len(), RawEventRef::Aligned(&ev), &self.bytes[off..]) {
            self.bytes.truncate(off);
            return Err(e);
        }
        ev.surface = SurfaceId::from_raw_or_null(ev.surface.raw());
        ev.node = NodeId::from_raw_or_null(ev.node.raw());
        ev.bytes = if len == 0 { RawEventBytes::EMPTY } else { RawEventBytes::new(ArenaOffset(off32), ByteLen(len32)) };
        self.events.push(ev);
        Ok(())
    }

    pub(super) fn try_append_pair(
        &mut self,
        first: &[u8],
        second: &[u8],
    ) -> Result<RawEventBytes, EventValidationError> {
        let total = first
            .len()
            .checked_add(second.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(EventValidationError::BytesLengthOverflow)?;
        if total == 0 {
            return Ok(RawEventBytes::EMPTY);
        }
        let off = u32::try_from(self.bytes.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        if off.checked_add(total).is_none() {
            return Err(EventValidationError::BytesLengthOverflow);
        }
        self.bytes.extend_from_slice(first);
        self.bytes.extend_from_slice(second);
        Ok(RawEventBytes::new(ArenaOffset(off), ByteLen(total)))
    }

    pub(super) fn try_push_sealed(
        &mut self,
        mut ev: NvEvent,
        data: &[u8],
    ) -> Result<(), EventValidationError> {
        self.check_event_room()?;
        ev.bytes = self.try_append_arena(data)?;
        self.events.push(ev);
        Ok(())
    }

    /// Copies a previously validated event into this batch, failing on `u32` capacity overflow.
    pub fn try_push_validated(&mut self, ev: ValidatedEvent<'_>) -> Result<(), EventValidationError> {
        let mut raw = ev.raw();
        raw.surface = ev.surface();
        raw.node = ev.node();
        self.try_push_sealed(raw, ev.bytes())
    }

    /// Copies a previously validated event into this batch, dropping it on `u32` overflow.
    pub fn push_validated(&mut self, ev: ValidatedEvent<'_>) {
        let _ = self.try_push_validated(ev);
    }

    /// Appends every event from `other` into this batch, failing on `u32` capacity overflow.
    pub fn try_extend_from_validated(
        &mut self,
        other: ValidatedEvents<'_>,
    ) -> Result<(), EventValidationError> {
        let next_len = self
            .events
            .len()
            .checked_add(other.len())
            .ok_or(EventValidationError::EventsLengthOverflow)?;
        if next_len > u32::MAX as usize {
            return Err(EventValidationError::EventsLengthOverflow);
        }
        self.events.reserve(other.len());
        for ev in other.iter() {
            self.try_push_validated(ev)?;
        }
        Ok(())
    }

    /// Appends every event from `other` into this batch, stopping if `u32` capacity overflows.
    pub fn extend_from_validated(&mut self, other: ValidatedEvents<'_>) {
        let _ = self.try_extend_from_validated(other);
    }

    /// Validates a raw [`NvEvent`] and payload slice at ingress before appending to this batch.
    pub fn try_push_raw(
        &mut self,
        mut ev: NvEvent,
        data: &[u8],
    ) -> Result<(), EventValidationError> {
        self.check_event_room()?;
        let idx = self.events.len();
        ev.bytes = RawEventBytes::new(
            ArenaOffset::ZERO,
            ByteLen(
                u32::try_from(data.len()).map_err(|_| EventValidationError::BytesLengthOverflow)?,
            ),
        );
        validate_one_event(idx, RawEventRef::Aligned(&ev), data)?;
        ev.surface = SurfaceId::from_raw_or_null(ev.surface.raw());
        ev.node = NodeId::from_raw_or_null(ev.node.raw());
        self.try_push_sealed(ev, data)
    }

    /// Pushes a generic table-scoped event with arbitrary raw payload words and binary data.
    ///
    /// Structured core tables (`NV_TABLE_INTERACTION`, `NV_TABLE_LAYOUT`, `NV_TABLE_GESTURE`,
    /// `NV_TABLE_DRAG_DROP`, `NV_TABLE_SCROLL`) are validated via [`Self::try_push_raw`] so safe
    /// callers can never seal malformed payloads (e.g., invalid UTF-8 in `Paste`).
    #[inline]
    pub fn push_table_event(&mut self, input: TableEventInput, event: EventId, data: &[u8]) {
        let ev = NvEvent::new(input.table, input.surface, input.node, input.timestamp, event)
            .with_flags(input.flags.without_internal_framing())
            .with_payload(input.payload);
        if is_structured_core_table(input.table) {
            let _ = self.try_push_raw(ev, data);
        } else {
            let _ = self.try_push_sealed(ev, data);
        }
    }

    /// Pushes a typed [`EventEnum`] event with raw payload words and binary data.
    #[inline]
    pub fn push_event<E: EventEnum>(&mut self, input: TableEventInput, event: E, data: &[u8]) {
        self.push_table_event(input, event.event_id(), data);
    }

    /// Pushes a generic table-scoped event carrying a UTF-8 text payload ([`EventFlags::UTF8_BYTES`]).
    #[inline]
    pub fn push_table_event_text(&mut self, input: TableEventInput, event: EventId, text: &str) {
        let ev = NvEvent::new(input.table, input.surface, input.node, input.timestamp, event)
            .with_flags(input.flags.without_internal_framing().union(EventFlags::UTF8_BYTES))
            .with_payload(input.payload);
        if is_structured_core_table(input.table) {
            let _ = self.try_push_raw(ev, text.as_bytes());
        } else {
            let _ = self.try_push_sealed(ev, text.as_bytes());
        }
    }

    /// Pushes a typed [`EventEnum`] event carrying a UTF-8 text payload ([`EventFlags::UTF8_BYTES`]).
    #[inline]
    pub fn push_event_text<E: EventEnum>(&mut self, input: TableEventInput, event: E, text: &str) {
        self.push_table_event_text(input, event.event_id(), text);
    }
}

/// Common header, flags, and 6-word inline payload for generic [`EventBatchBuf`] pushes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableEventInput {
    /// Owning table key (`NV_TABLE_*` or module table key).
    pub table: TableKey,
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Event modifier and framing flags.
    pub flags: EventFlags,
    /// Six inline 32-bit payload words.
    pub payload: [Word; 6],
}

impl TableEventInput {
    /// Creates a [`TableEventInput`] with empty flags and zeroed payload words.
    #[inline]
    pub const fn new(
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) -> Self {
        Self { table, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [0; 6] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{InteractionEvent, LayoutEvent, NV_PASTE_FLAG_HAS_TEXT, NV_PASTE_WIRE_MAGIC};

    #[test]
    fn push_table_event_validates_structured_core_paste_and_visibility() {
        let mut buf = EventBatchBuf::new();
        // Crafted Paste with invalid UTF-8 bytes must be rejected, never sealed for UB.
        let mut invalid_paste = Vec::with_capacity(18);
        invalid_paste.extend_from_slice(&NV_PASTE_WIRE_MAGIC.to_le_bytes());
        invalid_paste.extend_from_slice(&2u32.to_le_bytes());
        invalid_paste.extend_from_slice(&0u32.to_le_bytes());
        invalid_paste.extend_from_slice(&0u32.to_le_bytes());
        invalid_paste.extend_from_slice(&[0xFF, 0xFE]);
        let mut inp = TableEventInput::new(NV_TABLE_INTERACTION, SurfaceId::ROOT, NodeId::new(2, 1), TimestampUs(1));
        inp.payload = [NV_PASTE_FLAG_HAS_TEXT, 0, 2, 0, 0, 0];
        buf.push_event(inp, InteractionEvent::Paste, &invalid_paste);
        assert!(buf.is_empty(), "invalid UTF-8 Paste via push_event must be rejected");

        // `push_event_text` sets UTF8_BYTES (forbidden on Paste/Visibility) -> must also reject.
        buf.push_event_text(inp, InteractionEvent::Paste, "hi");
        assert!(buf.is_empty(), "UTF8_BYTES Paste via push_event_text must be rejected");

        // Non-empty 16-byte header slice when text_len=0, html_len=0, file_count=0 must be rejected.
        let mut empty_hdr = Vec::with_capacity(16);
        empty_hdr.extend_from_slice(&NV_PASTE_WIRE_MAGIC.to_le_bytes());
        empty_hdr.extend_from_slice(&[0u8; 12]);
        inp.payload = [NV_PASTE_FLAG_HAS_TEXT, 0, 0, 0, 0, 0];
        assert!(matches!(
            buf.try_push_raw(
                NvEvent::new(NV_TABLE_INTERACTION, SurfaceId::ROOT, NodeId::new(2, 1), TimestampUs(2), InteractionEvent::Paste.event_id())
                    .with_payload(inp.payload),
                &empty_hdr
            ),
            Err(EventValidationError::InvalidPaste { index: 0 })
        ));
        buf.push_event(inp, InteractionEvent::Paste, &empty_hdr);
        assert!(buf.is_empty(), "non-empty zero-payload Paste slice must be rejected");

        // Malformed Visibility (NaN ratio / non-empty slice) via push_event must be rejected.
        let mut vis = TableEventInput::new(NV_TABLE_LAYOUT, SurfaceId::ROOT, NodeId::new(2, 1), TimestampUs(3));
        vis.payload = [1, f32::NAN.to_bits(), 0, 0, 0, 0];
        buf.push_event(vis, LayoutEvent::Visibility, &[]);
        assert!(buf.is_empty(), "NaN Visibility ratio via push_event must be rejected");
    }
}
