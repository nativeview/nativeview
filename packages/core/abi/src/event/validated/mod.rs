//! Single-pass ingress-validated [`ValidatedEvents`] and [`ValidatedEvent`] zero-copy views.

mod item;

use core::fmt;
use core::mem::{align_of, size_of};

use crate::id::{ByteLen, EventFlags, NodeId, SurfaceId};

use super::{
    drag_event_forbids_payload_bytes, DragDropEvent, NvEvent, NvEventBatch,
    MAX_DRAG_PAYLOAD_BYTES, NV_EVENT_INLINE_KEY_CAP, NV_EVENT_SIZE, NV_TABLE_DRAG_DROP,
};

pub use item::ValidatedEvent;

/// Validation errors returned at [`ValidatedEvents`] FFI/wire ingress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventValidationError {
    /// Non-zero `event_count` paired with a null `events` pointer.
    NullEventsPointer,
    /// Non-zero `bytes_len` paired with a null `bytes` pointer.
    NullBytesPointer,
    /// Event array byte length overflowed `isize::MAX` or `u32::MAX`.
    EventsLengthOverflow,
    /// Byte arena length overflowed `isize::MAX` or `u32::MAX`.
    BytesLengthOverflow,
    /// Event `bytes` span extended beyond the companion byte arena.
    SpanOutOfBounds {
        /// Zero-based event index in the batch.
        index: usize,
        /// Declared byte offset into the arena.
        offset: u32,
        /// Declared byte length of the span.
        len: u32,
        /// Actual byte length of the companion arena.
        arena_len: usize,
    },
    /// Event flagged as carrying UTF-8 text contained invalid UTF-8 bytes.
    InvalidUtf8 {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Inline key byte length exceeded [`NV_EVENT_INLINE_KEY_CAP`] (16 bytes).
    InvalidInlineKeyLen {
        /// Zero-based event index in the batch.
        index: usize,
        /// Declared inline key length.
        len: u32,
    },
    /// Split key prefix length exceeded the event's arena byte span.
    InvalidSplitKeyLen {
        /// Zero-based event index in the batch.
        index: usize,
        /// Declared key byte length.
        key_len: u32,
        /// Actual byte length of the event's arena span.
        bytes_len: usize,
    },
    /// Custom event name prefix length exceeded the event's arena byte span.
    InvalidCustomNameLen {
        /// Zero-based event index in the batch.
        index: usize,
        /// Declared custom event name byte length.
        name_len: u32,
        /// Actual byte length of the event's arena span.
        bytes_len: usize,
    },
    /// Mutually exclusive framing flags were set on the same event.
    ConflictingFlags {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Target-local normalized pointer coordinates were non-finite.
    InvalidTargetLocalNorm {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Pointer `payload[3]` type / reserved bits, non-finite position, a targeted or non-raw-kind
    /// `RAW_POINTER` sample, or pointer flags on a non-pointer event.
    InvalidPointer {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Malformed `Magnify` / `Rotate` trackpad sample (non-finite position or delta, a
    /// non-positive magnify scale, an unknown phase, reserved words, byte framing, or a targeted
    /// `RAW_POINTER` sample).
    InvalidTrackpad {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Malformed `nv.gesture` event (unknown kind or phase, non-finite focal point, or bytes
    /// other than one valid `NvPanExt` on a `Pan`, valid `NvGestureTouch` records on a
    /// `StateChange`, or any bytes on a `Custom`).
    InvalidGesture {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Malformed `POINTER_EXT` record (length, range, finiteness, or clashing byte framing).
    InvalidPointerExt {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Drag payload exceeded [`MAX_DRAG_PAYLOAD_BYTES`].
    DragPayloadTooLarge {
        /// Zero-based event index in the batch.
        index: usize,
        /// Actual payload byte length.
        len: usize,
        /// Maximum permitted payload byte length.
        max: usize,
    },
    /// Non-empty payload bytes attached to a high-frequency drag event (`DragMove`/`DragOver`/`DragLeave`).
    UnexpectedDragPayload {
        /// Zero-based event index in the batch.
        index: usize,
        /// Raw `DragDropEvent` discriminant.
        event: u32,
        /// Unexpected payload byte length.
        len: usize,
    },
    /// Malformed [`super::InteractionEvent::Paste`] event header, file table, or reserved words.
    InvalidPaste {
        /// Zero-based event index in the batch.
        index: usize,
    },
    /// Paste payload exceeded [`super::MAX_PASTE_PAYLOAD_BYTES`].
    PastePayloadTooLarge {
        /// Zero-based event index in the batch.
        index: usize,
        /// Actual payload byte length.
        len: usize,
        /// Maximum permitted payload byte length.
        max: usize,
    },
    /// Malformed [`super::LayoutEvent::Visibility`] event flags, ratio, dimensions, or bytes.
    InvalidVisibility {
        /// Zero-based event index in the batch.
        index: usize,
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
pub(crate) enum RawEventRef<'a> {
    Aligned(&'a NvEvent),
    Foreign(&'a [u8; NV_EVENT_SIZE]),
}

impl<'a> RawEventRef<'a> {
    #[inline(always)]
    pub(crate) fn read(self) -> NvEvent {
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
    pub(super) const fn as_bytes(self) -> &'a [u8; NV_EVENT_SIZE] {
        match self {
            Self::Aligned(ev) => ev.as_bytes(),
            Self::Foreign(b) => b,
        }
    }
}

/// Validates one 64-byte event's span, framing flags, and UTF-8 invariants against `arena`.
pub(crate) fn validate_one_event(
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
    super::gesture::validate_gesture_event(index, &ev, slice)?;
    super::paste::validate_paste_event(index, &ev, slice)?;
    super::visibility::validate_visibility_event(index, &ev, slice)?;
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
    /// Empty validated event batch.
    pub const EMPTY: Self = Self {
        events: EventSlice::Aligned(&[]),
        bytes: &[],
    };

    #[inline(always)]
    pub(crate) const fn from_sealed_aligned(events: &'a [NvEvent], bytes: &'a [u8]) -> Self {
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

    /// Returns the underlying `&[NvEvent]` slice when backed by a 64-byte-aligned Rust slab.
    #[inline(always)]
    pub const fn as_aligned_slice(&self) -> Option<&'a [NvEvent]> {
        match self.events {
            EventSlice::Aligned(s) => Some(s),
            EventSlice::Foreign(_) => None,
        }
    }

    /// Returns the shared companion byte arena for this batch.
    #[inline(always)]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns a borrowed C ABI [`NvEventBatch`] view pointing into this validated batch.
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

    /// Returns the number of validated events in this batch.
    #[inline(always)]
    pub const fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when this batch contains zero events.
    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.events.len() == 0
    }

    /// Returns the validated event at `index`, or `None` if out of bounds.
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
        Some(ValidatedEvent::from_parts(ev, raw_ref, slice))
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

    /// Returns a zero-allocation iterator over every [`ValidatedEvent`] in this batch.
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
