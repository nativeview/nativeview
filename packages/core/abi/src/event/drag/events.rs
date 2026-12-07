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

impl EventBatchBuf {
    /// Pushes a [`DragDropEvent`] with bounded binary payload bytes, rejecting oversized payloads
    /// or non-empty bytes on `DragMove`/`DragOver`/`DragLeave`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_push_drag_event(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: DragDropEvent,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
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
            NvEvent::new(NV_TABLE_DRAG_DROP, surface, node, timestamp, event.event_id())
                .with_flags(flags.without_internal_framing())
                .with_payload(meta.pack_payload(x, y)),
            payload_bytes,
        )
    }

    /// Pushes a [`DragDropEvent::DragStart`] event with optional encoded [`DragPayload`] bytes.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_start(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::DragStart,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
    }

    /// Pushes a zero-arena-byte `DragMove` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_move(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragMove,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::DragEnd`] event carrying terminal outcome flags in `meta`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_end(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragEnd,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::DragEnter`] event with optional encoded [`DragPayload`] bytes.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_enter(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::DragEnter,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
    }

    /// Pushes a zero-arena-byte `DragOver` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_over(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragOver,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    /// Pushes a zero-arena-byte `DragLeave` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_leave(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragLeave,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    /// Pushes a [`DragDropEvent::Drop`] event with encoded [`DragPayload`] bytes.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drop(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::Drop,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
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
