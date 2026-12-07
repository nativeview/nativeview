//! Typed high-level event builder helpers on [`EventBatchBuf`].

use crate::id::{EventFlags, EventId, NodeId, SurfaceId, TimestampUs};

use super::{
    pointer_word3, EventBatchBuf, EventValidationError, InteractionEvent, LayoutEvent, NvEvent, ScrollEvent,
    NV_TABLE_CUSTOM, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT, NV_TABLE_SCROLL,
};

/// Capture-owner normalized `(norm_x, norm_y)` of point `(x, y)` inside the box
/// `(left, top, width, height)` (same coordinate space). `None` for non-finite or non-positive
/// boxes; values outside `[0.0, 1.0]` are kept so captured drags past the owner clamp in the
/// component. Single source for every host (Web `getBoundingClientRect`, Skia/headless layout).
#[inline]
pub fn target_local_norm(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
) -> Option<(f32, f32)> {
    let finite = left.is_finite() && top.is_finite() && width.is_finite() && height.is_finite();
    if !finite || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let nx = (x - left) / width;
    let ny = (y - top) / height;
    (nx.is_finite() && ny.is_finite()).then_some((nx, ny))
}

impl EventBatchBuf {
    /// Attaches target-local normalized `(norm_x, norm_y)` to the already pushed pointer event at
    /// `index` in place (`payload[4..6]` + [`EventFlags::TARGET_LOCAL_NORM`]), keeping the batch
    /// sealed: returns `false` and changes nothing for an out-of-range index, non-finite norms,
    /// or an inline-key event (whose payload words hold key bytes).
    pub fn set_target_local_norm(&mut self, index: usize, norm_x: f32, norm_y: f32) -> bool {
        let Some(ev) = self.events.get_mut(index) else {
            return false;
        };
        if !norm_x.is_finite() || !norm_y.is_finite() || ev.flags.contains(EventFlags::INLINE_KEY_UTF8) {
            return false;
        }
        ev.flags = ev.flags.union(EventFlags::TARGET_LOCAL_NORM);
        ev.payload[4] = norm_x.to_bits();
        ev.payload[5] = norm_y.to_bits();
        true
    }

    /// Pushes an [`InteractionEvent::Press`] event at `(x, y)` with click detail `0`.
    #[inline]
    pub fn push_press(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
    ) {
        self.push_press_with_detail(surface, node, timestamp, x, y, 0);
    }

    /// Pushes `InteractionEvent::Press` carrying W3C `UIEvent.detail` (click count) in `payload[2]`.
    #[inline]
    pub fn push_press_with_detail(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        detail: u32,
    ) {
        self.push_event(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Press,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), detail, 0, 0, 0],
            &[],
        );
    }

    /// Pushes an [`InteractionEvent::ContextMenu`] event at `(x, y)`.
    #[inline]
    pub fn push_context_menu(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
    ) {
        self.push_event(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::ContextMenu,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), 0, 0, 0, 0],
            &[],
        );
    }

    /// Pushes an [`InteractionEvent::Focus`] event with empty flags.
    #[inline]
    pub fn push_focus(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) {
        self.push_focus_with_flags(surface, node, timestamp, EventFlags::EMPTY);
    }

    /// Pushes an [`InteractionEvent::Focus`] event with explicit flags (e.g. [`EventFlags::FOCUS_VISIBLE`]).
    #[inline]
    pub fn push_focus_with_flags(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Focus,
            flags,
            [0; 6],
            &[],
        );
    }

    /// Pushes an [`InteractionEvent::Blur`] event.
    #[inline]
    pub fn push_blur(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) {
        self.push_event(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Blur,
            EventFlags::EMPTY,
            [0; 6],
            &[],
        );
    }

    /// Pushes a keyboard event (`KeyDown` or `KeyUp`), packing short keys inline (`<= 16` B) or split in the arena.
    #[allow(clippy::too_many_arguments)]
    pub fn push_key(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        key: &str,
        code: &str,
        flags: EventFlags,
        key_code: u32,
    ) {
        let mut payload = [0u32; 6];
        payload[0] = key_code;
        let base_flags = flags.without_internal_framing();
        if NvEvent::pack_inline_key(&mut payload, key) {
            let mut f = base_flags.union(EventFlags::INLINE_KEY_UTF8);
            if !code.is_empty() {
                f |= EventFlags::UTF8_BYTES;
            }
            let _ = self.try_push_sealed(
                NvEvent::new(NV_TABLE_INTERACTION, surface, node, timestamp, event.event_id())
                    .with_flags(f)
                    .with_payload(payload),
                code.as_bytes(),
            );
        } else {
            let Ok(klen) = u32::try_from(key.len()) else {
                return;
            };
            if self.check_event_room().is_err() {
                return;
            }
            let Ok(bytes) = self.try_append_pair(key.as_bytes(), code.as_bytes()) else {
                return;
            };
            payload[1] = klen;
            self.events.push(
                NvEvent::new(NV_TABLE_INTERACTION, surface, node, timestamp, event.event_id())
                    .with_flags(
                        base_flags
                            .union(EventFlags::KEY_SPLIT_BYTES)
                            .union(EventFlags::UTF8_BYTES),
                    )
                    .with_payload(payload)
                    .with_bytes(bytes),
            );
        }
    }

    /// Pushes an [`InteractionEvent::KeyDown`] event.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_key_down(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        key: &str,
        code: &str,
        flags: EventFlags,
        key_code: u32,
    ) {
        self.push_key(
            surface,
            node,
            timestamp,
            InteractionEvent::KeyDown,
            key,
            code,
            flags,
            key_code,
        );
    }

    /// Pushes an [`InteractionEvent::KeyUp`] event.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_key_up(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        key: &str,
        code: &str,
        flags: EventFlags,
        key_code: u32,
    ) {
        self.push_key(
            surface,
            node,
            timestamp,
            InteractionEvent::KeyUp,
            key,
            code,
            flags,
            key_code,
        );
    }

    /// Pushes a pointer event with zeroed buttons/type metadata.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_pointer(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        x: f32,
        y: f32,
        pointer_id: u32,
        flags: EventFlags,
    ) {
        self.push_pointer_ex(surface, node, timestamp, event, x, y, pointer_id, 0, 0, flags);
    }

    /// Pushes a pointer event with the standardized 6-word payload
    /// `[x.to_bits(), y.to_bits(), pointer_id, pointer_word3(buttons, pointer_type, false), 0, 0]`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_pointer_ex(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        x: f32,
        y: f32,
        pointer_id: u32,
        buttons: u16,
        pointer_type: u8,
        flags: EventFlags,
    ) {
        self.push_pointer_ex_norm(
            surface, node, timestamp, event, x, y, pointer_id, buttons, pointer_type, false, flags, None,
        );
    }

    /// Pushes a pointer event carrying W3C `isPrimary` (`primary`) and target-local normalized
    /// `norm = Some((norm_x, norm_y))` in `payload[4..6]` (guarded by
    /// [`EventFlags::TARGET_LOCAL_NORM`]); `None` or non-finite coordinates omit the norm so
    /// `InvalidTargetLocalNorm` never fires.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_pointer_ex_norm(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        x: f32,
        y: f32,
        pointer_id: u32,
        buttons: u16,
        pointer_type: u8,
        primary: bool,
        flags: EventFlags,
        norm: Option<(f32, f32)>,
    ) {
        let word3 = pointer_word3(buttons, pointer_type, primary);
        let ev = NvEvent::pointer(surface, node, timestamp, event, x, y, pointer_id, word3, flags, norm);
        let _ = self.try_push_raw(ev, &[]);
    }

    /// Pushes an [`InteractionEvent::PointerCancel`] event for `pointer_id`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_pointer_cancel(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        pointer_id: u32,
        flags: EventFlags,
    ) {
        self.push_pointer_ex(
            surface,
            node,
            timestamp,
            InteractionEvent::PointerCancel,
            x,
            y,
            pointer_id,
            0,
            0,
            flags,
        );
    }

    /// Pushes an [`InteractionEvent::Wheel`] event with scroll deltas `(delta_x, delta_y)`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_wheel(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        delta_x: f32,
        delta_y: f32,
        flags: EventFlags,
    ) {
        self.push_event(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Wheel,
            flags,
            [delta_x.to_bits(), delta_y.to_bits(), 0, 0, 0, 0],
            &[],
        );
    }

    /// Pushes a [`ScrollEvent::Scroll`] event carrying scroll offset and content dimensions.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_scroll(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        content_width: f32,
        content_height: f32,
    ) {
        self.push_scroll_event(surface, node, timestamp, ScrollEvent::Scroll, x, y, content_width, content_height);
    }

    /// Pushes a [`ScrollEvent::Snap`] event carrying the settled scroll offset and content dimensions.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_scroll_snap(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        content_width: f32,
        content_height: f32,
    ) {
        self.push_scroll_event(surface, node, timestamp, ScrollEvent::Snap, x, y, content_width, content_height);
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn push_scroll_event(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: ScrollEvent,
        x: f32,
        y: f32,
        content_width: f32,
        content_height: f32,
    ) {
        self.push_event(
            NV_TABLE_SCROLL,
            surface,
            node,
            timestamp,
            event,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), content_width.to_bits(), content_height.to_bits(), 0, 0],
            &[],
        );
    }

    /// Pushes a [`LayoutEvent::Layout`] event carrying resolved `(x, y, width, height)`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_layout(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        self.push_event(
            NV_TABLE_LAYOUT,
            surface,
            node,
            timestamp,
            LayoutEvent::Layout,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), width.to_bits(), height.to_bits(), 0, 0],
            &[],
        );
    }

    /// Inserts a zero-byte [`LayoutEvent::Layout`] record immediately before `index` (clamped to
    /// `self.len()`). Preserves every existing record's byte-slab offset.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn insert_layout_before(
        &mut self,
        index: usize,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let pos = index.min(self.events.len());
        self.push_layout(surface, node, timestamp, x, y, width, height);
        if pos + 1 < self.events.len() {
            let ev = self.events.pop().expect("just pushed");
            self.events.insert(pos, ev);
        }
    }

    /// Pushes a named custom event with explicit flags, failing on `u32` capacity overflow.
    pub fn try_push_custom_with_flags(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        name: &str,
        data: &[u8],
        flags: EventFlags,
    ) -> Result<(), EventValidationError> {
        self.check_event_room()?;
        let nlen = u32::try_from(name.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        let bytes = self.try_append_pair(name.as_bytes(), data)?;
        self.events.push(
            NvEvent::new(NV_TABLE_CUSTOM, surface, node, timestamp, EventId(0))
                .with_flags(flags.without_internal_framing().union(EventFlags::CUSTOM_NAMED))
                .with_payload([nlen, 0, 0, 0, 0, 0])
                .with_bytes(bytes),
        );
        Ok(())
    }

    /// Pushes a named custom event with default flags, failing on `u32` capacity overflow.
    pub fn try_push_custom(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        name: &str,
        data: &[u8],
    ) -> Result<(), EventValidationError> {
        self.try_push_custom_with_flags(surface, node, timestamp, name, data, EventFlags::EMPTY)
    }

    /// Pushes a named custom event with explicit flags, dropping it on `u32` overflow.
    pub fn push_custom_with_flags(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        name: &str,
        data: &[u8],
        flags: EventFlags,
    ) {
        let _ = self.try_push_custom_with_flags(surface, node, timestamp, name, data, flags);
    }

    /// Pushes a named custom event with default flags, dropping it on `u32` overflow.
    pub fn push_custom(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        name: &str,
        data: &[u8],
    ) {
        let _ = self.try_push_custom(surface, node, timestamp, name, data);
    }
}
