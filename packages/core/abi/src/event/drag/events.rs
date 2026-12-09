//! Drag-and-drop builder methods on [`EventBatchBuf`] and typed accessors on [`ValidatedEvent`].

use nativeview_codec::CodecError;

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{
    drag_event_forbids_payload_bytes, DragEventMeta, DragOutcomeFlags, DragPayload, DragSessionId,
    DragSourceKind, MAX_DRAG_PAYLOAD_BYTES,
};
use crate::event::{
    DragDropEvent, EventBatchBuf, EventValidationError, NvEvent, ValidatedEvent,
    NV_TABLE_DRAG_DROP,
};

/// Input fields for pushing a [`DragDropEvent`] into an [`EventBatchBuf`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Surface-space X coordinate in logical pixels.
    pub x: f32,
    /// Surface-space Y coordinate in logical pixels.
    pub y: f32,
    /// Packed drag session metadata.
    pub meta: DragEventMeta,
    /// Event modifier and framing flags.
    pub flags: EventFlags,
}

impl EventBatchBuf {
    /// Pushes a [`DragDropEvent`] with bounded binary payload bytes, rejecting oversized payloads
    /// or non-empty bytes on `DragMove`/`DragOver`/`DragLeave`.
    pub fn try_push_drag_event(
        &mut self,
        event: DragDropEvent,
        input: DragEventInput,
        payload_bytes: &[u8],
    ) -> Result<(), EventValidationError> {
        if payload_bytes.len() > MAX_DRAG_PAYLOAD_BYTES {
            return Err(EventValidationError::DragPayloadTooLarge {
                index: self.events.len(),
                len: payload_bytes.len(),
                max: MAX_DRAG_PAYLOAD_BYTES,
            });
        }
        if drag_event_forbids_payload_bytes(event) && !payload_bytes.is_empty() {
            return Err(EventValidationError::UnexpectedDragPayload {
                index: self.events.len(),
                event: event.event_id().raw(),
                len: payload_bytes.len(),
            });
        }
        self.try_push_sealed(
            NvEvent::new(NV_TABLE_DRAG_DROP, input.surface, input.node, input.timestamp, event.event_id())
                .with_flags(input.flags.without_internal_framing())
                .with_payload(input.meta.pack_payload(input.x, input.y)),
            payload_bytes,
        )
    }

    /// Pushes a [`DragDropEvent::DragStart`] event with optional encoded [`DragPayload`] bytes.
    #[inline]
    pub fn push_drag_start(&mut self, input: DragEventInput, payload_bytes: &[u8]) {
        let _ = self.try_push_drag_event(DragDropEvent::DragStart, input, payload_bytes);
    }

    /// Pushes a zero-arena-byte `DragMove` event (0 heap allocations in steady state).
    #[inline]
    pub fn push_drag_move(&mut self, input: DragEventInput) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            input.surface,
            input.node,
            input.timestamp,
            DragDropEvent::DragMove,
            input.flags,
            input.meta.pack_payload(input.x, input.y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::DragEnd`] event carrying terminal outcome flags in `meta`.
    #[inline]
    pub fn push_drag_end(&mut self, input: DragEventInput) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            input.surface,
            input.node,
            input.timestamp,
            DragDropEvent::DragEnd,
            input.flags,
            input.meta.pack_payload(input.x, input.y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::DragEnter`] event with optional encoded [`DragPayload`] bytes.
    #[inline]
    pub fn push_drag_enter(&mut self, input: DragEventInput, payload_bytes: &[u8]) {
        let _ = self.try_push_drag_event(DragDropEvent::DragEnter, input, payload_bytes);
    }

    /// Pushes a zero-arena-byte `DragOver` event (0 heap allocations in steady state).
    #[inline]
    pub fn push_drag_over(&mut self, input: DragEventInput) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            input.surface,
            input.node,
            input.timestamp,
            DragDropEvent::DragOver,
            input.flags,
            input.meta.pack_payload(input.x, input.y),
            &[],
        );
    }

    /// Pushes a zero-arena-byte `DragLeave` event (0 heap allocations in steady state).
    #[inline]
    pub fn push_drag_leave(&mut self, input: DragEventInput) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            input.surface,
            input.node,
            input.timestamp,
            DragDropEvent::DragLeave,
            input.flags,
            input.meta.pack_payload(input.x, input.y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::Drop`] event with encoded [`DragPayload`] bytes.
    #[inline]
    pub fn push_drop(&mut self, input: DragEventInput, payload_bytes: &[u8]) {
        let _ = self.try_push_drag_event(DragDropEvent::Drop, input, payload_bytes);
    }
}

impl ValidatedEvent<'_> {
    /// Decodes the [`DragDropEvent`] variant when `self.table() == NV_TABLE_DRAG_DROP`.
    #[inline(always)]
    pub fn drag_drop(&self) -> Option<DragDropEvent> {
        self.as_event(NV_TABLE_DRAG_DROP)
    }

    /// Returns the drag session identifier stored in `payload[2]`.
    #[inline(always)]
    pub const fn drag_session_id(&self) -> DragSessionId {
        DragSessionId(self.payload_u32(2))
    }

    /// Returns the drag origin (`Internal` vs `ExternalOs`) packed in `payload[3]`.
    #[inline(always)]
    pub const fn drag_source_kind(&self) -> DragSourceKind {
        DragSourceKind::from_u8((self.payload_u32(3) & 0xFF) as u8)
    }

    /// Returns the active `NV_DROP_EFFECT_*` byte packed in `payload[3]`.
    #[inline(always)]
    pub const fn drag_drop_effect(&self) -> u8 {
        ((self.payload_u32(3) >> 8) & 0xFF) as u8
    }

    /// Returns the allowed-effects bitmask packed in `payload[3]`.
    #[inline(always)]
    pub const fn drag_allowed_effects(&self) -> u8 {
        ((self.payload_u32(3) >> 16) & 0xFF) as u8
    }

    /// Returns the terminal [`DragOutcomeFlags`] packed in `payload[3]`.
    #[inline(always)]
    pub const fn drag_outcome_flags(&self) -> DragOutcomeFlags {
        DragOutcomeFlags(((self.payload_u32(3) >> 24) & 0xFF) as u8)
    }

    /// Returns `true` when the drag ended with a completed drop.
    #[inline(always)]
    pub const fn drag_dropped(&self) -> bool {
        self.drag_outcome_flags().dropped()
    }

    /// Returns `true` when the drag was cancelled.
    #[inline(always)]
    pub const fn drag_cancelled(&self) -> bool {
        self.drag_outcome_flags().cancelled()
    }

    /// Returns the originating node ID for internal drags (`NodeId::NULL` for external drops).
    #[inline(always)]
    pub const fn drag_source_node(&self) -> NodeId {
        NodeId::from_raw_or_null(self.payload_u32(4))
    }

    /// Returns the dragged item count stored in `payload[5]`.
    #[inline(always)]
    pub const fn drag_item_count(&self) -> u32 {
        self.payload_u32(5)
    }

    /// Unpacks all drag metadata fields from `payload[2..=5]`.
    #[inline(always)]
    pub const fn drag_meta(&self) -> DragEventMeta {
        DragEventMeta::unpack_payload(self.payload())
    }

    /// Decodes the event's arena bytes as a bounded [`DragPayload`].
    #[inline]
    pub fn decode_drag_payload(&self) -> Result<DragPayload, CodecError> {
        DragPayload::decode_bounded(self.bytes())
    }

    /// Decodes the event's arena bytes into a reusable [`DragPayload`] buffer.
    #[inline]
    pub fn decode_drag_payload_into(&self, out: &mut DragPayload) -> Result<(), CodecError> {
        DragPayload::decode_into(self.bytes(), out)
    }
}
