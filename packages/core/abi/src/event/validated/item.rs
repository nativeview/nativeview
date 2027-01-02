//! Zero-copy [`ValidatedEvent`] record wrapper and typed accessors.

use core::fmt;

use crate::id::{EventFlags, EventId, NodeId, SurfaceId, TimestampUs};
use crate::table::{TableKey, Word};

use super::RawEventRef;
use crate::event::{
    EventEnum, InteractionEvent, LayoutEvent, NvEvent, PastePayloadView, ScrollEvent,
    VisibilityChange, NV_TABLE_CUSTOM, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT, NV_TABLE_SCROLL,
};

/// One pre-validated 64-byte event borrowing its companion slice from [`super::ValidatedEvents`].
#[derive(Clone, Copy)]
pub struct ValidatedEvent<'a> {
    raw: NvEvent,
    raw_ref: RawEventRef<'a>,
    bytes: &'a [u8],
}

impl<'a> ValidatedEvent<'a> {
    #[inline(always)]
    pub(super) const fn from_parts(raw: NvEvent, raw_ref: RawEventRef<'a>, bytes: &'a [u8]) -> Self {
        Self { raw, raw_ref, bytes }
    }

    /// Returns a copy of the underlying raw [`NvEvent`] record.
    #[inline(always)] pub const fn raw(&self) -> NvEvent { self.raw }
    /// Returns the monotonic event timestamp in microseconds.
    #[inline(always)] pub const fn timestamp(&self) -> TimestampUs { self.raw.timestamp }
    /// Returns the owning table key (`NV_TABLE_*` or module table key).
    #[inline(always)] pub const fn table(&self) -> TableKey { self.raw.table }
    /// Returns the canonicalized target [`SurfaceId`].
    #[inline(always)] pub const fn surface(&self) -> SurfaceId { SurfaceId::from_raw_or_null(self.raw.surface.raw()) }
    /// Returns the canonicalized target [`NodeId`] (`NodeId::NULL` for raw untargeted pointer samples).
    #[inline(always)] pub const fn node(&self) -> NodeId { NodeId::from_raw_or_null(self.raw.node.raw()) }
    /// Returns the table-scoped [`EventId`] discriminant.
    #[inline(always)] pub const fn event(&self) -> EventId { self.raw.event }
    /// Returns the event [`EventFlags`] bitmask.
    #[inline(always)] pub const fn flags(&self) -> EventFlags { self.raw.flags }
    /// Returns the six inline 32-bit payload words.
    #[inline(always)] pub const fn payload(&self) -> [Word; 6] { self.raw.payload }
    /// Returns the validated companion byte slice belonging to this event.
    #[inline(always)] pub const fn bytes(&self) -> &'a [u8] { self.bytes }

    /// Decodes the event discriminant into typed [`EventEnum`] `E` when `self.table() == table`.
    #[inline(always)]
    pub fn as_event<E: EventEnum>(&self, table: TableKey) -> Option<E> {
        if self.raw.table == table { E::from_event_id(self.raw.event) } else { None }
    }

    /// Decodes an [`InteractionEvent`] when `table == NV_TABLE_INTERACTION`.
    #[inline(always)] pub fn interaction(&self) -> Option<InteractionEvent> { self.as_event(NV_TABLE_INTERACTION) }
    /// Decodes a [`ScrollEvent`] when `table == NV_TABLE_SCROLL`.
    #[inline(always)] pub fn scroll_event(&self) -> Option<ScrollEvent> { self.as_event(NV_TABLE_SCROLL) }
    /// Decodes a [`LayoutEvent`] when `table == NV_TABLE_LAYOUT`.
    #[inline(always)] pub fn layout_event(&self) -> Option<LayoutEvent> { self.as_event(NV_TABLE_LAYOUT) }
    /// Zero-copy [`PastePayloadView`] when this event is [`InteractionEvent::Paste`].
    #[inline(always)]
    pub fn paste_payload(&self) -> Option<PastePayloadView<'a>> {
        (self.interaction() == Some(InteractionEvent::Paste))
            .then(|| PastePayloadView::from_validated(&self.raw, self.bytes))
    }
    /// Decoded [`VisibilityChange`] when this event is [`LayoutEvent::Visibility`].
    #[inline(always)]
    pub fn visibility_change(&self) -> Option<VisibilityChange> {
        (self.layout_event() == Some(LayoutEvent::Visibility))
            .then(|| VisibilityChange::from_validated(&self.raw))
    }
    /// Returns the visibility boolean (`Some(true/false)`) for [`LayoutEvent::Visibility`].
    #[inline(always)]
    pub fn is_visible(&self) -> Option<bool> {
        self.visibility_change().map(|v| v.visible)
    }
    /// Returns the intersection ratio (`0.0..=1.0`) for [`LayoutEvent::Visibility`].
    #[inline(always)]
    pub fn intersection_ratio(&self) -> Option<f32> {
        self.visibility_change().map(|v| v.ratio)
    }
    /// The viewport event hosts report the surface size with (`EventBatchBuf::push_viewport`):
    /// a [`LayoutEvent::Layout`] of [`crate::ROOT_NODE_ID`].
    #[inline]
    pub fn is_viewport(&self) -> bool {
        self.node() == crate::ROOT_NODE_ID && self.layout_event() == Some(LayoutEvent::Layout)
    }

    /// A non-composing, non-repeat `KeyDown` of a [`crate::CLOSE_REQUEST_KEYS`] key: left
    /// unconsumed by every listener it is a close request ([INV:close-request-single-path]). An
    /// auto-repeat is never one, so holding Escape closes one overlay, not one per repeat.
    #[inline]
    pub fn is_close_request_key_down(&self) -> bool {
        self.interaction() == Some(InteractionEvent::KeyDown)
            && !self.is_composing()
            && !self.repeat()
            && crate::is_close_request_key(self.key())
    }

    /// Returns `true` when this event is a named custom event (`NV_TABLE_CUSTOM` + `CUSTOM_NAMED`).
    #[inline(always)] pub const fn is_custom(&self) -> bool { self.raw.table.0 == NV_TABLE_CUSTOM.0 && self.raw.flags.contains(EventFlags::CUSTOM_NAMED) }

    /// Reads `payload[idx]` as `f32`.
    #[inline(always)] pub const fn payload_f32(&self, idx: usize) -> f32 { self.raw.payload_f32(idx) }
    /// Reads `payload[idx]` as `u32`.
    #[inline(always)] pub const fn payload_u32(&self, idx: usize) -> u32 { self.raw.payload_u32(idx) }
    /// Reads `payload[idx..idx + 2]` as little-endian `u64`.
    #[inline(always)] pub const fn payload_u64(&self, idx: usize) -> u64 { self.raw.payload_u64(idx) }
    /// Reads `payload[idx..idx + 2]` as little-endian `f64`.
    #[inline(always)] pub const fn payload_f64(&self, idx: usize) -> f64 { self.raw.payload_f64(idx) }
    /// Returns the X coordinate (`payload_f32(0)`).
    #[inline(always)] pub const fn x(&self) -> f32 { self.raw.payload_f32(0) }
    /// Returns the Y coordinate (`payload_f32(1)`).
    #[inline(always)] pub const fn y(&self) -> f32 { self.raw.payload_f32(1) }
    /// Returns the horizontal wheel delta (`payload_f32(0)`).
    #[inline(always)] pub const fn delta_x(&self) -> f32 { self.raw.payload_f32(0) }
    /// Returns the vertical wheel delta (`payload_f32(1)`).
    #[inline(always)] pub const fn delta_y(&self) -> f32 { self.raw.payload_f32(1) }
    /// Returns the layout/content width (`payload_f32(2)`).
    #[inline(always)] pub const fn width(&self) -> f32 { self.raw.payload_f32(2) }
    /// Returns the layout/content height (`payload_f32(3)`).
    #[inline(always)] pub const fn height(&self) -> f32 { self.raw.payload_f32(3) }
    /// Returns the 0-based snapped item index carried by a [`ScrollEvent::Snap`] event
    /// (`payload_u32(4)` encoded as `index + 1`; `0` = none/unspecified).
    #[inline(always)]
    pub const fn scroll_snap_index(&self) -> Option<u32> {
        let raw = self.raw.payload_u32(4);
        if raw > 0 { Some(raw - 1) } else { None }
    }
    /// Returns the pointer contact identifier (`payload_u32(2)`).
    #[inline(always)] pub const fn pointer_id(&self) -> u32 { self.raw.payload_u32(2) }
    /// Returns the pressed pointer buttons bitmask (`payload[3]` bits `0..=15`).
    #[inline(always)] pub const fn pointer_buttons(&self) -> u16 { (self.raw.payload_u32(3) & 0xFFFF) as u16 }
    /// Returns the `NV_POINTER_TYPE_*` device discriminant (`payload[3]` bits `16..=23`).
    #[inline(always)] pub const fn pointer_type(&self) -> u8 { ((self.raw.payload_u32(3) >> 16) & 0xFF) as u8 }
    /// How somebody asked for the context menu of a `ContextMenu` event.
    #[inline(always)] pub const fn menu_input(&self) -> crate::MenuInput { crate::MenuInput::from_u8(self.raw.payload_u32(2) as u8) }
    /// Returns the legacy numeric key code (`payload_u32(0)`).
    #[inline(always)] pub const fn key_code(&self) -> u32 { self.raw.payload_u32(0) }

    /// Returns `true` when Meta/Command modifier is held.
    #[inline(always)] pub const fn meta(&self) -> bool { self.raw.flags.meta() }
    /// Returns `true` when Control modifier is held.
    #[inline(always)] pub const fn ctrl(&self) -> bool { self.raw.flags.ctrl() }
    /// Returns `true` when Shift modifier is held.
    #[inline(always)] pub const fn shift(&self) -> bool { self.raw.flags.shift() }
    /// Returns `true` when Alt/Option modifier is held.
    #[inline(always)] pub const fn alt(&self) -> bool { self.raw.flags.alt() }
    /// Returns `true` when this key event is an auto-repeat.
    #[inline(always)] pub const fn repeat(&self) -> bool { self.raw.flags.repeat() }
    /// Returns `true` when Meta/Command or Control modifier is held.
    #[inline(always)] pub const fn has_primary_modifier(&self) -> bool { self.raw.flags.has_primary_modifier() }
    /// Returns the 3-bit triggering pointer button index.
    #[inline(always)] pub const fn pointer_button(&self) -> u8 { self.raw.flags.pointer_button() }
    /// Returns `true` when pointer capture is active.
    #[inline(always)] pub const fn is_capture(&self) -> bool { self.raw.flags.is_capture() }
    /// Returns `true` when IME composition is active.
    #[inline(always)] pub const fn is_composing(&self) -> bool { self.raw.flags.is_composing() }
    /// Returns `true` when `:focus-visible` modality applies.
    #[inline(always)] pub const fn focus_visible(&self) -> bool { self.raw.flags.focus_visible() }
    /// Returns `true` when focus is inside an editable text input.
    #[inline(always)] pub const fn in_text_input(&self) -> bool { self.raw.flags.in_text_input() }
    /// Returns `true` when focus is on an interactive activation control.
    #[inline(always)] pub const fn in_interactive_control(&self) -> bool { self.raw.flags.in_interactive_control() }

    /// Returns `true` when an element beside every surface has the focus, such as a field of the
    /// page around it or a panel that a browser extension lays over it.
    #[inline(always)] pub const fn outside_surface(&self) -> bool { self.raw.flags.outside_surface() }

    /// Returns target-local normalized X coordinate when [`EventFlags::TARGET_LOCAL_NORM`] is set.
    #[inline(always)] pub const fn target_norm_x(&self) -> Option<f32> {
        if self.raw.flags.has_target_local_norm() {
            Some(self.raw.payload_f32(4))
        } else {
            None
        }
    }

    /// Returns target-local normalized Y coordinate when [`EventFlags::TARGET_LOCAL_NORM`] is set.
    #[inline(always)] pub const fn target_norm_y(&self) -> Option<f32> {
        if self.raw.flags.has_target_local_norm() {
            Some(self.raw.payload_f32(5))
        } else {
            None
        }
    }

    /// `false` when the event targets its node only ([`EventFlags::NO_BUBBLE`]).
    #[inline(always)] pub const fn bubbles(&self) -> bool { self.raw.flags.bubbles() }

    /// Zero-alloc pre-validated UTF-8 text payload (`""` for keyboard code/split and custom events).
    #[inline(always)]
    pub fn text(&self) -> &'a str {
        if self.raw.flags.has_utf8_text() {
            // SAFETY: `EventFlags::UTF8_BYTES` was validated on `self.bytes` at ingress.
            unsafe { core::str::from_utf8_unchecked(self.bytes) }
        } else {
            ""
        }
    }

    /// Zero-alloc W3C key string (`<= 16 B` inline fast path or `KEY_SPLIT_BYTES` arena).
    #[inline(always)]
    pub fn key(&self) -> &'a str {
        if self.raw.flags.contains(EventFlags::INLINE_KEY_UTF8) {
            let len = self.raw.payload[1] as usize;
            // SAFETY: `len <= 16` and UTF-8 validity of `raw_bytes[40..40+len]` were verified at ingress.
            unsafe { core::str::from_utf8_unchecked(&self.raw_ref.as_bytes()[40..40 + len]) }
        } else if self.raw.flags.contains(EventFlags::KEY_SPLIT_BYTES) {
            let klen = self.raw.payload[1] as usize;
            // SAFETY: `klen <= self.bytes.len()` and UTF-8 validity of `self.bytes[..klen]` were verified at ingress.
            unsafe { core::str::from_utf8_unchecked(self.bytes.get_unchecked(..klen)) }
        } else {
            ""
        }
    }

    /// Zero-alloc physical key code string.
    #[inline(always)]
    pub fn code(&self) -> &'a str {
        if self.raw.flags.contains(EventFlags::INLINE_KEY_UTF8)
            && self.raw.flags.contains(EventFlags::UTF8_BYTES)
        {
            // SAFETY: `EventFlags::UTF8_BYTES` was validated on `self.bytes` at ingress.
            unsafe { core::str::from_utf8_unchecked(self.bytes) }
        } else if self.raw.flags.contains(EventFlags::KEY_SPLIT_BYTES) {
            let klen = self.raw.payload[1] as usize;
            // SAFETY: `klen <= self.bytes.len()` and UTF-8 validity of `self.bytes[klen..]` were verified at ingress.
            unsafe { core::str::from_utf8_unchecked(self.bytes.get_unchecked(klen..)) }
        } else {
            ""
        }
    }

    /// Zero-alloc custom event name (`NV_TABLE_CUSTOM` + `EventFlags::CUSTOM_NAMED`).
    #[inline(always)]
    pub fn custom_name(&self) -> &'a str {
        if self.raw.flags.contains(EventFlags::CUSTOM_NAMED) {
            let nlen = self.raw.payload[0] as usize;
            // SAFETY: `nlen <= self.bytes.len()` and UTF-8 validity of `self.bytes[..nlen]` were verified at ingress.
            unsafe { core::str::from_utf8_unchecked(self.bytes.get_unchecked(..nlen)) }
        } else {
            ""
        }
    }

    /// Raw custom event payload bytes following the name prefix.
    #[inline(always)]
    pub fn custom_data(&self) -> &'a [u8] {
        if self.raw.flags.contains(EventFlags::CUSTOM_NAMED) {
            let nlen = self.raw.payload[0] as usize;
            // SAFETY: `nlen <= self.bytes.len()` was verified at ingress.
            unsafe { self.bytes.get_unchecked(nlen..) }
        } else {
            self.bytes
        }
    }
}

impl fmt::Debug for ValidatedEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValidatedEvent")
            .field("table", &self.raw.table)
            .field("surface", &self.surface())
            .field("node", &self.node())
            .field("event", &self.raw.event)
            .field("flags", &self.raw.flags)
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}
