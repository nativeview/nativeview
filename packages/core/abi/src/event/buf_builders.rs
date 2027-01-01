//! Typed high-level event builder helpers on [`EventBatchBuf`].

use crate::id::{EventFlags, EventId, NodeId, SurfaceId, TimestampUs};

use super::{
    EventBatchBuf, EventValidationError, InteractionEvent, LayoutEvent, NvEvent, PointerEventInput,
    ScrollEvent, TableEventInput, NV_TABLE_CUSTOM, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT,
    NV_TABLE_SCROLL,
};

/// Input fields for pushing a keyboard [`InteractionEvent`] (`KeyDown` or `KeyUp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEventInput<'a> {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Logical W3C key value (e.g. `"Enter"`, `"a"`, `"ArrowDown"`).
    pub key: &'a str,
    /// Physical W3C key code (e.g. `"Enter"`, `"KeyA"`), or `""` when omitted.
    pub code: &'a str,
    /// Modifier and framing flags.
    pub flags: EventFlags,
    /// Legacy numeric key code (`0` when unused).
    pub key_code: u32,
}

impl<'a> KeyEventInput<'a> {
    /// Creates a key event input with empty `code`, empty `flags`, and `key_code = 0`.
    #[inline]
    pub const fn new(surface: SurfaceId, node: NodeId, timestamp: TimestampUs, key: &'a str) -> Self {
        Self { surface, node, timestamp, key, code: "", flags: EventFlags::EMPTY, key_code: 0 }
    }
}

/// Input fields for pushing a [`ScrollEvent`] (`Scroll` or `Snap`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Horizontal scroll offset in logical pixels.
    pub x: f32,
    /// Vertical scroll offset in logical pixels.
    pub y: f32,
    /// Scrollable content width in logical pixels.
    pub content_width: f32,
    /// Scrollable content height in logical pixels.
    pub content_height: f32,
}

/// Input fields for pushing a [`ScrollEvent::Prepare`] speculative content rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollPrepareEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target scroll container node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Speculative content rectangle X origin in logical pixels.
    pub x: f32,
    /// Speculative content rectangle Y origin in logical pixels.
    pub y: f32,
    /// Speculative content rectangle width in logical pixels.
    pub width: f32,
    /// Speculative content rectangle height in logical pixels.
    pub height: f32,
}

/// Input fields for pushing a [`LayoutEvent::Layout`] or [`LayoutEvent::Resize`] geometry event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Resolved X coordinate in logical pixels.
    pub x: f32,
    /// Resolved Y coordinate in logical pixels.
    pub y: f32,
    /// Resolved box width in logical pixels.
    pub width: f32,
    /// Resolved box height in logical pixels.
    pub height: f32,
}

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

    /// Says of the already pushed `Focus` event at `index` that people came there with keys
    /// ([`EventFlags::FOCUS_VISIBLE`]). Returns `false` and changes nothing for any other event.
    pub fn set_focus_visible(&mut self, index: usize) -> bool {
        let is_focus = self
            .as_validated()
            .get(index)
            .is_some_and(|ev| ev.interaction() == Some(InteractionEvent::Focus));
        if is_focus {
            let ev = &mut self.events[index];
            ev.flags = ev.flags.union(EventFlags::FOCUS_VISIBLE);
        }
        is_focus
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
        self.push_press_with_modifiers(surface, node, timestamp, x, y, detail, EventFlags::EMPTY);
    }

    /// [`Self::push_press_with_detail`] of an input with modifier keys: `input_flags` are those of
    /// the click, pointer or key event that presses, of which the modifiers stay.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn push_press_with_modifiers(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        detail: u32,
        input_flags: EventFlags,
    ) {
        self.push_event(
            TableEventInput {
                table: NV_TABLE_INTERACTION,
                surface,
                node,
                timestamp,
                flags: input_flags.modifiers(),
                payload: [x.to_bits(), y.to_bits(), detail, 0, 0, 0],
            },
            InteractionEvent::Press,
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
            TableEventInput {
                table: NV_TABLE_INTERACTION,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [x.to_bits(), y.to_bits(), 0, 0, 0, 0],
            },
            InteractionEvent::ContextMenu,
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
            TableEventInput {
                table: NV_TABLE_INTERACTION,
                surface,
                node,
                timestamp,
                flags,
                payload: [0; 6],
            },
            InteractionEvent::Focus,
            &[],
        );
    }

    /// Pushes an [`InteractionEvent::Blur`] event.
    #[inline]
    pub fn push_blur(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) {
        self.push_event(
            TableEventInput::new(NV_TABLE_INTERACTION, surface, node, timestamp),
            InteractionEvent::Blur,
            &[],
        );
    }

    /// Pushes a keyboard event (`KeyDown` or `KeyUp`), packing short keys inline (`<= 16` B) or split in the arena.
    pub fn push_key(&mut self, event: InteractionEvent, input: KeyEventInput<'_>) {
        let mut payload = [0u32; 6];
        payload[0] = input.key_code;
        let base_flags = input.flags.without_internal_framing();
        if NvEvent::pack_inline_key(&mut payload, input.key) {
            let mut f = base_flags.union(EventFlags::INLINE_KEY_UTF8);
            if !input.code.is_empty() {
                f |= EventFlags::UTF8_BYTES;
            }
            let _ = self.try_push_sealed(
                NvEvent::new(NV_TABLE_INTERACTION, input.surface, input.node, input.timestamp, event.event_id())
                    .with_flags(f)
                    .with_payload(payload),
                input.code.as_bytes(),
            );
        } else {
            let Ok(klen) = u32::try_from(input.key.len()) else {
                return;
            };
            if self.check_event_room().is_err() {
                return;
            }
            let Ok(bytes) = self.try_append_pair(input.key.as_bytes(), input.code.as_bytes()) else {
                return;
            };
            payload[1] = klen;
            self.events.push(
                NvEvent::new(NV_TABLE_INTERACTION, input.surface, input.node, input.timestamp, event.event_id())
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
    #[inline]
    pub fn push_key_down(&mut self, input: KeyEventInput<'_>) {
        self.push_key(InteractionEvent::KeyDown, input);
    }

    /// Pushes an [`InteractionEvent::KeyUp`] event.
    #[inline]
    pub fn push_key_up(&mut self, input: KeyEventInput<'_>) {
        self.push_key(InteractionEvent::KeyUp, input);
    }

    /// Pushes a targeted pointer event carrying buttons, device type, W3C `isPrimary`, and
    /// optional target-local normalized `(norm_x, norm_y)` coordinates in `payload[4..6]`.
    #[inline]
    pub fn push_pointer(&mut self, input: PointerEventInput) {
        let ev = NvEvent::pointer(input);
        let _ = self.try_push_raw(ev, &[]);
    }

    /// Pushes an [`InteractionEvent::Wheel`] event with scroll deltas `(delta_x, delta_y)`.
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
            TableEventInput {
                table: NV_TABLE_INTERACTION,
                surface,
                node,
                timestamp,
                flags,
                payload: [delta_x.to_bits(), delta_y.to_bits(), 0, 0, 0, 0],
            },
            InteractionEvent::Wheel,
            &[],
        );
    }

    /// Pushes a [`ScrollEvent::Scroll`] event carrying scroll offset and content dimensions.
    #[inline]
    pub fn push_scroll(&mut self, input: ScrollEventInput) {
        self.push_scroll_event(ScrollEvent::Scroll, input, 0, EventFlags::EMPTY);
    }

    /// Pushes a [`ScrollEvent::Scroll`] event of a container that `is_held`: it still waits for the content that it needs to
    /// reach a requested offset ([`EventFlags::SCROLL_HELD`]).
    #[inline]
    pub fn push_scroll_held(&mut self, input: ScrollEventInput, is_held: bool) {
        let flags = if is_held { EventFlags::SCROLL_HELD } else { EventFlags::EMPTY };
        self.push_scroll_event(ScrollEvent::Scroll, input, 0, flags);
    }

    /// Pushes a [`ScrollEvent::Snap`] event carrying the settled scroll offset and content dimensions.
    #[inline]
    pub fn push_scroll_snap(&mut self, input: ScrollEventInput) {
        self.push_scroll_event(ScrollEvent::Snap, input, 0, EventFlags::EMPTY);
    }

    /// Pushes a [`ScrollEvent::Snap`] event carrying the settled scroll offset, content dimensions,
    /// and optional 0-based snapped item index (encoded in `payload[4]` as `index + 1`; `0` = none).
    #[inline]
    pub fn push_scroll_snap_at(&mut self, input: ScrollEventInput, item_index: Option<u32>) {
        let encoded = item_index.map_or(0, |i| i.saturating_add(1));
        self.push_scroll_event(ScrollEvent::Snap, input, encoded, EventFlags::EMPTY);
    }

    /// Pushes a [`ScrollEvent::Prepare`] event carrying a speculative content rect `(x, y, width, height)`.
    #[inline]
    pub fn push_scroll_prepare(&mut self, input: ScrollPrepareEventInput) {
        self.push_scroll_event(
            ScrollEvent::Prepare,
            ScrollEventInput {
                surface: input.surface,
                node: input.node,
                timestamp: input.timestamp,
                x: input.x,
                y: input.y,
                content_width: input.width,
                content_height: input.height,
            },
            0,
            EventFlags::EMPTY,
        );
    }

    #[inline]
    fn push_scroll_event(&mut self, event: ScrollEvent, input: ScrollEventInput, word4: u32, flags: EventFlags) {
        self.push_event(
            TableEventInput {
                table: NV_TABLE_SCROLL,
                surface: input.surface,
                node: input.node,
                timestamp: input.timestamp,
                flags,
                payload: [
                    input.x.to_bits(),
                    input.y.to_bits(),
                    input.content_width.to_bits(),
                    input.content_height.to_bits(),
                    word4,
                    0,
                ],
            },
            event,
            &[],
        );
    }

    /// Pushes a [`LayoutEvent::Layout`] event carrying resolved `(x, y, width, height)`.
    #[inline]
    pub fn push_layout(&mut self, input: LayoutEventInput) {
        self.push_event(
            TableEventInput {
                table: NV_TABLE_LAYOUT,
                surface: input.surface,
                node: input.node,
                timestamp: input.timestamp,
                flags: EventFlags::EMPTY,
                payload: [
                    input.x.to_bits(),
                    input.y.to_bits(),
                    input.width.to_bits(),
                    input.height.to_bits(),
                    0,
                    0,
                ],
            },
            LayoutEvent::Layout,
            &[],
        );
    }

    /// Pushes the viewport event hosts report the surface size with: a [`LayoutEvent::Layout`]
    /// of [`crate::ROOT_NODE_ID`] at `(0, 0, width, height)` (`ValidatedEvent::is_viewport`).
    #[inline]
    pub fn push_viewport(&mut self, surface: SurfaceId, timestamp: TimestampUs, width: f32, height: f32) {
        self.push_layout(LayoutEventInput {
            surface,
            node: crate::ROOT_NODE_ID,
            timestamp,
            x: 0.0,
            y: 0.0,
            width,
            height,
        });
    }

    /// Pushes a size-only [`LayoutEvent::Resize`] event using the same `NvLayoutEvent` payload
    /// layout with `(0.0, 0.0, width, height)`.
    #[inline]
    pub fn push_resize(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        width: f32,
        height: f32,
    ) {
        self.push_event(
            TableEventInput {
                table: NV_TABLE_LAYOUT,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [
                    0.0f32.to_bits(),
                    0.0f32.to_bits(),
                    width.to_bits(),
                    height.to_bits(),
                    0,
                    0,
                ],
            },
            LayoutEvent::Resize,
            &[],
        );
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
