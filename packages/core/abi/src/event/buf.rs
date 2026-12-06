//! Reusable owned [`EventBatchBuf`] builder sealing all [`ValidatedEvents`] invariants by
//! construction (see `wire.rs` for the `NV0V` v2 binary wire codec).

use crate::id::{ArenaOffset, ByteLen, EventFlags, EventId, NodeId, SurfaceId, TimestampUs};
use crate::table::{TableKey, Word};

use super::validated::{validate_one_event, RawEventRef};
use super::{
    EventEnum, EventValidationError, NvEvent, NvEventBatch, RawEventBytes, ValidatedEvent,
    ValidatedEvents,
};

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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(events: usize, bytes: usize) -> Self {
        Self {
            events: Vec::with_capacity(events),
            bytes: Vec::with_capacity(bytes),
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.events.clear();
        self.bytes.clear();
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    #[inline(always)]
    pub fn events(&self) -> &[NvEvent] {
        &self.events
    }

    #[inline(always)]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[inline(always)]
    pub fn as_validated(&self) -> ValidatedEvents<'_> {
        ValidatedEvents::from_sealed_aligned(&self.events, &self.bytes)
    }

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

    pub fn try_push_validated(&mut self, ev: ValidatedEvent<'_>) -> Result<(), EventValidationError> {
        let mut raw = ev.raw();
        raw.surface = ev.surface();
        raw.node = ev.node();
        self.try_push_sealed(raw, ev.bytes())
    }

    pub fn push_validated(&mut self, ev: ValidatedEvent<'_>) {
        let _ = self.try_push_validated(ev);
    }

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

    pub fn extend_from_validated(&mut self, other: ValidatedEvents<'_>) {
        let _ = self.try_extend_from_validated(other);
    }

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

    #[allow(clippy::too_many_arguments)]
    pub fn push_table_event(
        &mut self,
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: EventId,
        flags: EventFlags,
        payload: [Word; 6],
        data: &[u8],
    ) {
        let _ = self.try_push_sealed(
            NvEvent::new(table, surface, node, timestamp, event)
                .with_flags(flags.without_internal_framing())
                .with_payload(payload),
            data,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_event<E: EventEnum>(
        &mut self,
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: E,
        flags: EventFlags,
        payload: [Word; 6],
        data: &[u8],
    ) {
        self.push_table_event(
            table,
            surface,
            node,
            timestamp,
            event.event_id(),
            flags,
            payload,
            data,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_table_event_text(
        &mut self,
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: EventId,
        flags: EventFlags,
        payload: [Word; 6],
        text: &str,
    ) {
        let _ = self.try_push_sealed(
            NvEvent::new(table, surface, node, timestamp, event)
                .with_flags(flags.without_internal_framing().union(EventFlags::UTF8_BYTES))
                .with_payload(payload),
            text.as_bytes(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_event_text<E: EventEnum>(
        &mut self,
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: E,
        flags: EventFlags,
        payload: [Word; 6],
        text: &str,
    ) {
        self.push_table_event_text(
            table,
            surface,
            node,
            timestamp,
            event.event_id(),
            flags,
            payload,
            text,
        );
    }
}
