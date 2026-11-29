//! Typed high-level event builder helpers on [`EventBatchBuf`].

use crate::id::{EventFlags, EventId, NodeId, SurfaceId, TimestampUs};

use super::{
    EventBatchBuf, EventValidationError, InteractionEvent, LayoutEvent, NveEvent, ScrollEvent,
    TextInputEvent, NVE_TABLE_CUSTOM, NVE_TABLE_INTERACTION, NVE_TABLE_LAYOUT, NVE_TABLE_SCROLL,
    NVE_TABLE_TEXT_INPUT,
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

    #[inline]
    pub fn push_press(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
    ) {
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Press,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), 0, 0, 0, 0],
            &[],
        );
    }

    #[inline]
    pub fn push_long_press(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
    ) {
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::LongPress,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), 0, 0, 0, 0],
            &[],
        );
    }

    #[inline]
    pub fn push_focus(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) {
        self.push_focus_with_flags(surface, node, timestamp, EventFlags::EMPTY);
    }

    #[inline]
    pub fn push_focus_with_flags(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        flags: EventFlags,
    ) {
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Focus,
            flags,
            [0; 6],
            &[],
        );
    }

    #[inline]
    pub fn push_blur(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) {
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Blur,
            EventFlags::EMPTY,
            [0; 6],
            &[],
        );
    }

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
        if NveEvent::pack_inline_key(&mut payload, key) {
            let mut f = base_flags.union(EventFlags::INLINE_KEY_UTF8);
            if !code.is_empty() {
                f |= EventFlags::UTF8_BYTES;
            }
            let _ = self.try_push_sealed(
                NveEvent::new(NVE_TABLE_INTERACTION, surface, node, timestamp, event.event_id())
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
                NveEvent::new(NVE_TABLE_INTERACTION, surface, node, timestamp, event.event_id())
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
    /// `[x.to_bits(), y.to_bits(), pointer_id, buttons | ((pointer_type as u32) << 16), 0, 0]`.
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
        let packed = u32::from(buttons) | (u32::from(pointer_type) << 16);
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            event,
            EventFlags(flags.0 & !EventFlags::TARGET_LOCAL_NORM.0),
            [x.to_bits(), y.to_bits(), pointer_id, packed, 0, 0],
            &[],
        );
    }

    /// Pushes a pointer event carrying target-local normalized `norm = Some((norm_x, norm_y))` in
    /// `payload[4..6]` (guarded by [`EventFlags::TARGET_LOCAL_NORM`]); `None` or non-finite
    /// coordinates degrade to [`Self::push_pointer_ex`] so `InvalidTargetLocalNorm` never fires.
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
        flags: EventFlags,
        norm: Option<(f32, f32)>,
    ) {
        let Some((norm_x, norm_y)) = norm.filter(|(nx, ny)| nx.is_finite() && ny.is_finite())
        else {
            self.push_pointer_ex(
                surface,
                node,
                timestamp,
                event,
                x,
                y,
                pointer_id,
                buttons,
                pointer_type,
                flags,
            );
            return;
        };
        let packed = u32::from(buttons) | (u32::from(pointer_type) << 16);
        self.push_event(
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            event,
            flags.union(EventFlags::TARGET_LOCAL_NORM),
            [
                x.to_bits(),
                y.to_bits(),
                pointer_id,
                packed,
                norm_x.to_bits(),
                norm_y.to_bits(),
            ],
            &[],
        );
    }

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
            NVE_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Wheel,
            flags,
            [delta_x.to_bits(), delta_y.to_bits(), 0, 0, 0, 0],
            &[],
        );
    }

    #[inline]
    pub fn push_text_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(
            NVE_TABLE_TEXT_INPUT,
            surface,
            node,
            timestamp,
            TextInputEvent::Change,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }

    #[inline]
    pub fn push_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(
            NVE_TABLE_TEXT_INPUT,
            surface,
            node,
            timestamp,
            TextInputEvent::Submit,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }

    #[inline]
    pub fn push_composition(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: TextInputEvent,
        text: &str,
    ) {
        self.push_event_text(
            NVE_TABLE_TEXT_INPUT,
            surface,
            node,
            timestamp,
            event,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }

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
        self.push_event(
            NVE_TABLE_SCROLL,
            surface,
            node,
            timestamp,
            ScrollEvent::Scroll,
            EventFlags::EMPTY,
            [
                x.to_bits(),
                y.to_bits(),
                content_width.to_bits(),
                content_height.to_bits(),
                0,
                0,
            ],
            &[],
        );
    }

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
            NVE_TABLE_LAYOUT,
            surface,
            node,
            timestamp,
            LayoutEvent::Layout,
            EventFlags::EMPTY,
            [x.to_bits(), y.to_bits(), width.to_bits(), height.to_bits(), 0, 0],
            &[],
        );
    }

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
            NveEvent::new(NVE_TABLE_CUSTOM, surface, node, timestamp, EventId(0))
                .with_flags(flags.without_internal_framing().union(EventFlags::CUSTOM_NAMED))
                .with_payload([nlen, 0, 0, 0, 0, 0])
                .with_bytes(bytes),
        );
        Ok(())
    }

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
