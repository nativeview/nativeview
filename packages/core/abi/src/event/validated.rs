//! Single-pass ingress-validated [`ValidatedEvents`] and [`ValidatedEvent`] zero-copy views.

use core::fmt;
use core::mem::{align_of, size_of};

use crate::id::{ByteLen, EventFlags, EventId, NodeId, SurfaceId, TimestampUs};
use crate::table::{TableKey, Word};

use super::{
    drag_event_forbids_payload_bytes, DragDropEvent, EventEnum, InteractionEvent, LayoutEvent,
    NvEvent, NvEventBatch, ScrollEvent, MAX_DRAG_PAYLOAD_BYTES, NV_EVENT_INLINE_KEY_CAP,
    NV_EVENT_SIZE, NV_TABLE_CUSTOM, NV_TABLE_DRAG_DROP, NV_TABLE_INTERACTION,
    NV_TABLE_LAYOUT, NV_TABLE_SCROLL,
};

/// Validation errors returned at [`ValidatedEvents`] FFI/wire ingress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventValidationError {
    NullEventsPointer,
    NullBytesPointer,
    EventsLengthOverflow,
    BytesLengthOverflow,
    SpanOutOfBounds {
        index: usize,
        offset: u32,
        len: u32,
        arena_len: usize,
    },
    InvalidUtf8 {
        index: usize,
    },
    InvalidInlineKeyLen {
        index: usize,
        len: u32,
    },
    InvalidSplitKeyLen {
        index: usize,
        key_len: u32,
        bytes_len: usize,
    },
    InvalidCustomNameLen {
        index: usize,
        name_len: u32,
        bytes_len: usize,
    },
    ConflictingFlags {
        index: usize,
    },
    InvalidTargetLocalNorm {
        index: usize,
    },
    /// Pointer `payload[3]` type / reserved bits, non-finite position, a targeted or non-raw-kind
    /// `RAW_POINTER` sample, or pointer flags on a non-pointer event.
    InvalidPointer {
        index: usize,
    },
    /// Malformed `POINTER_EXT` record (length, range, finiteness, or clashing byte framing).
    InvalidPointerExt {
        index: usize,
    },
    DragPayloadTooLarge {
        index: usize,
        len: usize,
        max: usize,
    },
    UnexpectedDragPayload {
        index: usize,
        event: u32,
        len: usize,
    },
}

impl fmt::Display for EventValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for EventValidationError {}

#[derive(Clone, Copy)]
pub(super) enum EventSlice<'a> {
    Aligned(&'a [NvEvent]),
    Foreign(&'a [[u8; NV_EVENT_SIZE]]),
}

impl<'a> EventSlice<'a> {
    #[inline(always)]
    const fn len(self) -> usize {
        match self {
            Self::Aligned(s) => s.len(),
            Self::Foreign(s) => s.len(),
        }
    }

    #[inline(always)]
    fn get(self, idx: usize) -> Option<RawEventRef<'a>> {
        match self {
            Self::Aligned(s) => s.get(idx).map(RawEventRef::Aligned),
            Self::Foreign(s) => s.get(idx).map(RawEventRef::Foreign),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum RawEventRef<'a> {
    Aligned(&'a NvEvent),
    Foreign(&'a [u8; NV_EVENT_SIZE]),
}

impl<'a> RawEventRef<'a> {
    #[inline(always)]
    pub(super) fn read(self) -> NvEvent {
        match self {
            Self::Aligned(ev) => *ev,
            Self::Foreign(bytes) => {
                // SAFETY: `NvEvent` is `#[repr(C)]`, exactly 64 bytes, and every field accepts
                // all bit patterns.
                unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<NvEvent>()) }
            }
        }
    }

    #[inline(always)]
    const fn as_bytes(self) -> &'a [u8; NV_EVENT_SIZE] {
        match self {
            Self::Aligned(ev) => ev.as_bytes(),
            Self::Foreign(b) => b,
        }
    }
}

/// Validates one 64-byte event's span, framing flags, and UTF-8 invariants against `arena`.
pub(super) fn validate_one_event(
    index: usize,
    raw_ref: RawEventRef<'_>,
    arena: &[u8],
) -> Result<(), EventValidationError> {
    let ev = raw_ref.read();
    let off = ev.bytes.offset.as_usize();
    let len = ev.bytes.len.as_usize();
    let end = off
        .checked_add(len)
        .ok_or(EventValidationError::SpanOutOfBounds {
            index,
            offset: ev.bytes.offset.raw(),
            len: ev.bytes.len.raw(),
            arena_len: arena.len(),
        })?;
    let slice = arena
        .get(off..end)
        .ok_or(EventValidationError::SpanOutOfBounds {
            index,
            offset: ev.bytes.offset.raw(),
            len: ev.bytes.len.raw(),
            arena_len: arena.len(),
        })?;

    let flags = ev.flags;
    let has_utf8 = flags.contains(EventFlags::UTF8_BYTES);
    let has_inline_key = flags.contains(EventFlags::INLINE_KEY_UTF8);
    let has_split_key = flags.contains(EventFlags::KEY_SPLIT_BYTES);
    let has_custom = flags.contains(EventFlags::CUSTOM_NAMED);
    let has_target_norm = flags.contains(EventFlags::TARGET_LOCAL_NORM);

    if (has_inline_key && has_split_key)
        || (has_custom && (has_inline_key || has_split_key))
        || (has_target_norm && has_inline_key)
    {
        return Err(EventValidationError::ConflictingFlags { index });
    }
    if has_target_norm
        && (!ev.payload_f32(4).is_finite() || !ev.payload_f32(5).is_finite())
    {
        return Err(EventValidationError::InvalidTargetLocalNorm { index });
    }
    super::pointer::validate_pointer_event(index, &ev, slice)?;
    if has_utf8 && core::str::from_utf8(slice).is_err() {
        return Err(EventValidationError::InvalidUtf8 { index });
    }
    if has_inline_key {
        let klen = ev.payload[1];
        if klen as usize > NV_EVENT_INLINE_KEY_CAP {
            return Err(EventValidationError::InvalidInlineKeyLen { index, len: klen });
        }
        let inline_slice = &raw_ref.as_bytes()[40..40 + klen as usize];
        if core::str::from_utf8(inline_slice).is_err() {
            return Err(EventValidationError::InvalidUtf8 { index });
        }
    }
    if has_split_key {
        let klen = ev.payload[1] as usize;
        if klen > slice.len() {
            return Err(EventValidationError::InvalidSplitKeyLen {
                index,
                key_len: ev.payload[1],
                bytes_len: slice.len(),
            });
        }
        if has_utf8 {
            // SAFETY: `slice` was validated as UTF-8 under `has_utf8` above.
            let full = unsafe { core::str::from_utf8_unchecked(slice) };
            if !full.is_char_boundary(klen) {
                return Err(EventValidationError::InvalidUtf8 { index });
            }
        } else if core::str::from_utf8(&slice[..klen]).is_err()
            || core::str::from_utf8(&slice[klen..]).is_err()
        {
            return Err(EventValidationError::InvalidUtf8 { index });
        }
    }
    if has_custom {
        let nlen = ev.payload[0] as usize;
        if nlen > slice.len() {
            return Err(EventValidationError::InvalidCustomNameLen {
                index,
                name_len: ev.payload[0],
                bytes_len: slice.len(),
            });
        }
        if core::str::from_utf8(&slice[..nlen]).is_err() {
            return Err(EventValidationError::InvalidUtf8 { index });
        }
    }
    if ev.table == NV_TABLE_DRAG_DROP {
        if slice.len() > MAX_DRAG_PAYLOAD_BYTES {
            return Err(EventValidationError::DragPayloadTooLarge {
                index,
                len: slice.len(),
                max: MAX_DRAG_PAYLOAD_BYTES,
            });
        }
        if !slice.is_empty()
            && DragDropEvent::from_event_id(ev.event)
                .is_some_and(drag_event_forbids_payload_bytes)
        {
            return Err(EventValidationError::UnexpectedDragPayload {
                index,
                event: ev.event.raw(),
                len: slice.len(),
            });
        }
    }
    Ok(())
}

/// Ingress-validated zero-copy view over an [`NvEventBatch`].
#[derive(Clone, Copy)]
pub struct ValidatedEvents<'a> {
    events: EventSlice<'a>,
    bytes: &'a [u8],
}

impl<'a> ValidatedEvents<'a> {
    pub const EMPTY: Self = Self {
        events: EventSlice::Aligned(&[]),
        bytes: &[],
    };

    #[inline(always)]
    pub(super) const fn from_sealed_aligned(events: &'a [NvEvent], bytes: &'a [u8]) -> Self {
        Self {
            events: EventSlice::Aligned(events),
            bytes,
        }
    }

    /// Validates a Rust slice pair `(events, bytes)` in a single linear pass.
    pub fn validate(events: &'a [NvEvent], bytes: &'a [u8]) -> Result<Self, EventValidationError> {
        for (idx, ev) in events.iter().enumerate() {
            validate_one_event(idx, RawEventRef::Aligned(ev), bytes)?;
        }
        Ok(Self {
            events: EventSlice::Aligned(events),
            bytes,
        })
    }

    /// Validates an FFI [`NvEventBatch`] in a single linear pass, accepting both 64-byte-aligned
    /// Rust slabs and naturally-aligned foreign C/Swift/Dart 64-byte-stride arrays.
    ///
    /// # Safety
    /// When `batch.event_count > 0`, `batch.events` must point to `batch.event_count` initialized
    /// 64-byte `NvEvent` records valid and immutable for `'a`. When `batch.bytes_len > 0`,
    /// `batch.bytes` must point to `batch.bytes_len` initialized bytes valid and immutable for `'a`.
    pub unsafe fn try_from_raw(batch: NvEventBatch) -> Result<Self, EventValidationError> {
        let ev_count = batch.event_count as usize;
        let bytes_len = batch.bytes_len.as_usize();

        let bytes = if bytes_len == 0 {
            &[]
        } else {
            if batch.bytes.is_null() {
                return Err(EventValidationError::NullBytesPointer);
            }
            if bytes_len > isize::MAX as usize {
                return Err(EventValidationError::BytesLengthOverflow);
            }
            // SAFETY: Non-null and `<= isize::MAX` checked; caller guarantees valid readable bytes.
            unsafe { core::slice::from_raw_parts(batch.bytes, bytes_len) }
        };

        let events = if ev_count == 0 {
            EventSlice::Aligned(&[])
        } else {
            if batch.events.is_null() {
                return Err(EventValidationError::NullEventsPointer);
            }
            let total_bytes = ev_count
                .checked_mul(size_of::<NvEvent>())
                .ok_or(EventValidationError::EventsLengthOverflow)?;
            if total_bytes > isize::MAX as usize {
                return Err(EventValidationError::EventsLengthOverflow);
            }
            if (batch.events as usize).is_multiple_of(align_of::<NvEvent>()) {
                // SAFETY: Non-null, 64-byte aligned, and `<= isize::MAX` verified; caller guarantees initialized records.
                EventSlice::Aligned(unsafe { core::slice::from_raw_parts(batch.events, ev_count) })
            } else {
                // SAFETY: Non-null and `<= isize::MAX` verified; `[u8; 64]` has alignment 1 and exact stride 64.
                EventSlice::Foreign(unsafe {
                    core::slice::from_raw_parts(
                        batch.events.cast::<[u8; NV_EVENT_SIZE]>(),
                        ev_count,
                    )
                })
            }
        };

        for idx in 0..events.len() {
            if let Some(raw_ref) = events.get(idx) {
                validate_one_event(idx, raw_ref, bytes)?;
            }
        }
        Ok(Self { events, bytes })
    }

    /// Validates `batch` at an `extern "C"` boundary, returning [`Self::EMPTY`] on malformed input.
    ///
    /// # Safety
    /// Same pointer-validity requirements as [`Self::try_from_raw`].
    #[inline]
    pub unsafe fn from_raw(batch: NvEventBatch) -> Self {
        // SAFETY: Forwarded directly to `try_from_raw`.
        unsafe { Self::try_from_raw(batch) }.unwrap_or(Self::EMPTY)
    }

    #[inline(always)]
    pub const fn as_aligned_slice(&self) -> Option<&'a [NvEvent]> {
        match self.events {
            EventSlice::Aligned(s) => Some(s),
            EventSlice::Foreign(_) => None,
        }
    }

    #[inline(always)]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[inline]
    pub const fn as_raw_batch(&self) -> NvEventBatch {
        let (ptr, count) = match self.events {
            EventSlice::Aligned(s) => (s.as_ptr(), s.len()),
            EventSlice::Foreign(s) => (s.as_ptr().cast::<NvEvent>(), s.len()),
        };
        let event_count = if count > u32::MAX as usize {
            u32::MAX
        } else {
            count as u32
        };
        let bytes_len = if self.bytes.len() > u32::MAX as usize {
            u32::MAX
        } else {
            self.bytes.len() as u32
        };
        NvEventBatch {
            events: if event_count == 0 {
                core::ptr::null()
            } else {
                ptr
            },
            bytes: if bytes_len == 0 {
                core::ptr::null()
            } else {
                self.bytes.as_ptr()
            },
            event_count,
            bytes_len: ByteLen(bytes_len),
        }
    }

    #[inline(always)]
    pub const fn len(&self) -> usize {
        self.events.len()
    }

    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.events.len() == 0
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<ValidatedEvent<'a>> {
        let raw_ref = self.events.get(index)?;
        let mut ev = raw_ref.read();
        ev.surface = SurfaceId::from_raw_or_null(ev.surface.raw());
        ev.node = NodeId::from_raw_or_null(ev.node.raw());
        let off = ev.bytes.offset.as_usize();
        let len = ev.bytes.len.as_usize();
        // SAFETY: `off..off+len` was validated against `self.bytes.len()` at `ValidatedEvents` ingress.
        let slice = unsafe { self.bytes.get_unchecked(off..off + len) };
        Some(ValidatedEvent {
            raw: ev,
            raw_ref,
            bytes: slice,
        })
    }

    /// The events before `mid` and from `mid` on (clamped to the length): zero-copy views that
    /// stay validated (each event's bytes range still lies in the shared byte slab).
    #[inline]
    pub fn split_at(&self, mid: usize) -> (Self, Self) {
        let mid = mid.min(self.len());
        let (head, tail) = match self.events {
            EventSlice::Aligned(s) => (EventSlice::Aligned(&s[..mid]), EventSlice::Aligned(&s[mid..])),
            EventSlice::Foreign(s) => (EventSlice::Foreign(&s[..mid]), EventSlice::Foreign(&s[mid..])),
        };
        (Self { events: head, bytes: self.bytes }, Self { events: tail, bytes: self.bytes })
    }

    #[inline]
    pub const fn iter(&self) -> ValidatedEventsIter<'a> {
        ValidatedEventsIter {
            batch: *self,
            index: 0,
        }
    }
}

impl fmt::Debug for ValidatedEvents<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValidatedEvents")
            .field("len", &self.len())
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

impl<'a> IntoIterator for ValidatedEvents<'a> {
    type Item = ValidatedEvent<'a>;
    type IntoIter = ValidatedEventsIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over [`ValidatedEvent`] records inside [`ValidatedEvents`].
#[derive(Clone, Copy)]
pub struct ValidatedEventsIter<'a> {
    batch: ValidatedEvents<'a>,
    index: usize,
}

impl<'a> Iterator for ValidatedEventsIter<'a> {
    type Item = ValidatedEvent<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let ev = self.batch.get(self.index)?;
        self.index += 1;
        Some(ev)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.batch.len().saturating_sub(self.index);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for ValidatedEventsIter<'_> {}

/// One pre-validated 64-byte event borrowing its companion slice from [`ValidatedEvents`].
#[derive(Clone, Copy)]
pub struct ValidatedEvent<'a> {
    raw: NvEvent,
    raw_ref: RawEventRef<'a>,
    bytes: &'a [u8],
}

impl<'a> ValidatedEvent<'a> {
    #[inline(always)] pub const fn raw(&self) -> NvEvent { self.raw }
    #[inline(always)] pub const fn timestamp(&self) -> TimestampUs { self.raw.timestamp }
    #[inline(always)] pub const fn table(&self) -> TableKey { self.raw.table }
    #[inline(always)] pub const fn surface(&self) -> SurfaceId { SurfaceId::from_raw_or_null(self.raw.surface.raw()) }
    #[inline(always)] pub const fn node(&self) -> NodeId { NodeId::from_raw_or_null(self.raw.node.raw()) }
    #[inline(always)] pub const fn event(&self) -> EventId { self.raw.event }
    #[inline(always)] pub const fn flags(&self) -> EventFlags { self.raw.flags }
    #[inline(always)] pub const fn payload(&self) -> [Word; 6] { self.raw.payload }
    #[inline(always)] pub const fn bytes(&self) -> &'a [u8] { self.bytes }

    #[inline(always)]
    pub fn as_event<E: EventEnum>(&self, table: TableKey) -> Option<E> {
        if self.raw.table == table { E::from_event_id(self.raw.event) } else { None }
    }

    #[inline(always)] pub fn interaction(&self) -> Option<InteractionEvent> { self.as_event(NV_TABLE_INTERACTION) }
    #[inline(always)] pub fn scroll_event(&self) -> Option<ScrollEvent> { self.as_event(NV_TABLE_SCROLL) }
    #[inline(always)] pub fn layout_event(&self) -> Option<LayoutEvent> { self.as_event(NV_TABLE_LAYOUT) }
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
    #[inline(always)] pub const fn is_custom(&self) -> bool { self.raw.table.0 == NV_TABLE_CUSTOM.0 && self.raw.flags.contains(EventFlags::CUSTOM_NAMED) }

    #[inline(always)] pub const fn payload_f32(&self, idx: usize) -> f32 { self.raw.payload_f32(idx) }
    #[inline(always)] pub const fn payload_u32(&self, idx: usize) -> u32 { self.raw.payload_u32(idx) }
    #[inline(always)] pub const fn payload_u64(&self, idx: usize) -> u64 { self.raw.payload_u64(idx) }
    #[inline(always)] pub const fn payload_f64(&self, idx: usize) -> f64 { self.raw.payload_f64(idx) }
    #[inline(always)] pub const fn x(&self) -> f32 { self.raw.payload_f32(0) }
    #[inline(always)] pub const fn y(&self) -> f32 { self.raw.payload_f32(1) }
    #[inline(always)] pub const fn delta_x(&self) -> f32 { self.raw.payload_f32(0) }
    #[inline(always)] pub const fn delta_y(&self) -> f32 { self.raw.payload_f32(1) }
    #[inline(always)] pub const fn width(&self) -> f32 { self.raw.payload_f32(2) }
    #[inline(always)] pub const fn height(&self) -> f32 { self.raw.payload_f32(3) }
    #[inline(always)] pub const fn pointer_id(&self) -> u32 { self.raw.payload_u32(2) }
    #[inline(always)] pub const fn pointer_buttons(&self) -> u16 { (self.raw.payload_u32(3) & 0xFFFF) as u16 }
    #[inline(always)] pub const fn pointer_type(&self) -> u8 { ((self.raw.payload_u32(3) >> 16) & 0xFF) as u8 }
    #[inline(always)] pub const fn key_code(&self) -> u32 { self.raw.payload_u32(0) }

    #[inline(always)] pub const fn meta(&self) -> bool { self.raw.flags.meta() }
    #[inline(always)] pub const fn ctrl(&self) -> bool { self.raw.flags.ctrl() }
    #[inline(always)] pub const fn shift(&self) -> bool { self.raw.flags.shift() }
    #[inline(always)] pub const fn alt(&self) -> bool { self.raw.flags.alt() }
    #[inline(always)] pub const fn repeat(&self) -> bool { self.raw.flags.repeat() }
    #[inline(always)] pub const fn has_primary_modifier(&self) -> bool { self.raw.flags.has_primary_modifier() }
    #[inline(always)] pub const fn pointer_button(&self) -> u8 { self.raw.flags.pointer_button() }
    #[inline(always)] pub const fn is_capture(&self) -> bool { self.raw.flags.is_capture() }
    #[inline(always)] pub const fn is_composing(&self) -> bool { self.raw.flags.is_composing() }
    #[inline(always)] pub const fn focus_visible(&self) -> bool { self.raw.flags.focus_visible() }
    #[inline(always)] pub const fn in_text_input(&self) -> bool { self.raw.flags.in_text_input() }
    #[inline(always)] pub const fn target_norm_x(&self) -> Option<f32> {
        if self.raw.flags.has_target_local_norm() {
            Some(self.raw.payload_f32(4))
        } else {
            None
        }
    }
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
