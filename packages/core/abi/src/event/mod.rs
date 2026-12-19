//! Uniform pointer-free 64-byte [`NvEvent`], [`NvEventBatch`], [`EventEnum`], [`EventSet`],
//! ingress-validated [`ValidatedEvents`], and reusable [`EventBatchBuf`].

mod buf;
mod buf_builders;
mod drag;
mod gesture;
#[cfg(test)]
mod gesture_tests;
mod pointer;
#[cfg(test)]
mod pointer_tests;
mod set;
#[cfg(test)]
mod tests;
mod validated;
mod wire;

use nativeview_abi_macros::{EventEnum, NvAbi};
use nativeview_hash::Key64;

use crate::id::{ArenaOffset, ByteLen, EventFlags, EventId, NodeId, SurfaceId, TimestampUs};
use crate::table::{TableKey, Word};

pub use buf::{EventBatchBuf, TableEventInput};
pub use buf_builders::{
    target_local_norm, KeyEventInput, LayoutEventInput, ScrollEventInput, ScrollPrepareEventInput,
};
pub use drag::{
    drag_event_forbids_payload_bytes, DragEventInput, DragEventMeta, DragFileEntry, DragFileHandle,
    DragOutcomeFlags, DragPayload, DragSessionId, DragSourceKind, MAX_DRAG_FILES,
    MAX_DRAG_PAYLOAD_BYTES, NV_DRAG_MAX_FILES, NV_DRAG_MAX_PAYLOAD_BYTES,
    NV_DRAG_OUTCOME_CANCELLED, NV_DRAG_OUTCOME_DROPPED, NV_DRAG_SOURCE_EXTERNAL_OS,
    NV_DRAG_SOURCE_INTERNAL, NV_DROP_EFFECT_COPY, NV_DROP_EFFECT_LINK, NV_DROP_EFFECT_MOVE,
    NV_DROP_EFFECT_NONE,
};
pub(crate) use drag::DRAG_ABI_CONSTS;
pub(crate) use gesture::GESTURE_ABI_CONSTS;
pub use gesture::{
    gesture_word0, is_trackpad_kind, GestureEventInput, GestureEventKind, NvGesturePhase,
    NvGestureTouch, NvGestureTouchPhase, NvPanExt, NvTrackpadPhase, RawTrackpadInput,
    NV_GESTURE_MAX_TOUCHES, NV_GESTURE_PHASE_SHIFT, NV_GESTURE_POINTERS_SHIFT, NV_GESTURE_SLOT_MASK,
    NV_GESTURE_TOUCH_SHIFT, NV_GESTURE_TOUCH_SIZE, NV_PAN_EXT_SIZE,
};
pub(crate) use pointer::POINTER_ABI_CONSTS;
pub use pointer::{
    is_pointer_kind, is_raw_pointer_kind, pointer_word3, NvPointerExt, NvPointerSample,
    PointerEventInput, RawPointerInput, ResolvedPointerTarget, NV_POINTER_BUTTONS_MASK,
    NV_POINTER_EXT_SIZE, NV_POINTER_ID_ALL, NV_POINTER_MAX_COALESCED, NV_POINTER_PRIMARY_BIT,
    NV_POINTER_RESERVED_MASK, NV_POINTER_SAMPLE_SIZE, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_SHIFT, NV_POINTER_TYPE_TOUCH,
};
pub use wire::{NV_EVENT_WIRE_HEADER_SIZE, NV_EVENT_WIRE_MAGIC, NV_EVENT_WIRE_VERSION};
pub use set::{EventEnum, EventSet, EventSetIter};
pub use validated::{
    EventValidationError, ValidatedEvent, ValidatedEvents, ValidatedEventsIter,
};

const _: () = assert!(
    cfg!(target_endian = "little"),
    "NvEvent inline UTF-8 packing and cross-language ABI require little-endian byte order"
);

nativeview_abi_macros::abi_consts! {
    pub(crate) const EVENT_ABI_CONSTS;

    /// Exact byte size of one uniform [`NvEvent`] record (one 64-byte cache line).
    pub const NV_EVENT_SIZE: usize = 64;
    /// Cache-line alignment of [`NvEvent`] in Rust slabs.
    pub const NV_EVENT_ALIGN: usize = 64;
    /// Maximum inline UTF-8 key byte length stored inside [`NvEvent::payload`]`[2..6]`.
    pub const NV_EVENT_INLINE_KEY_CAP: usize = 16;
}

nativeview_abi_macros::abi_consts! {
    pub(crate) const SCROLL_SNAP_ABI_CONSTS;

    /// Numerator of the proximity scroll-snap snapport ratio (`30 / 100 = 0.30`).
    pub const NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM: u32 = 30;
    /// Denominator of the proximity scroll-snap snapport ratio (`30 / 100 = 0.30`).
    pub const NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN: u32 = 100;
    /// Maximum proximity scroll-snap capture distance in logical pixels (`200 px`).
    pub const NV_SCROLL_SNAP_PROXIMITY_MAX_PX: u32 = 200;
}

nativeview_abi_macros::abi_consts! {
    pub(crate) const EVENT_TABLE_ABI_CONSTS;

    /// Canonical compile-time table key for `Interaction` (`nv.interaction`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_INTERACTION: TableKey = Key64::of("nv.interaction");
    /// Canonical compile-time table key for `Scroll` (`nv.scroll`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_SCROLL: TableKey = Key64::of("nv.scroll");
    /// Canonical compile-time table key for `Layout` (`nv.layout`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_LAYOUT: TableKey = Key64::of("nv.layout");
    /// Canonical compile-time table key for `DragDrop` (`nv.drag_drop`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_DRAG_DROP: TableKey = Key64::of("nv.drag_drop");
    /// Canonical compile-time table key for ad-hoc named custom host events (`nv.custom`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_CUSTOM: TableKey = Key64::of("nv.custom");
    /// Canonical compile-time table key for recognized gestures (`nv.gesture`).
    #[nativeview_abi(hex)]
    pub const NV_TABLE_GESTURE: TableKey = Key64::of("nv.gesture");
}

nativeview_abi_macros::abi_consts! {
    pub(crate) const EVENT_FLAG_ABI_CONSTS (impl EventFlags, prefix = "NV_EVENT_FLAG_");

    /// Meta / Command modifier flag (bit 0).
    #[nativeview_abi(hex)]
    pub const MOD_META: Self = Self(1 << 0);
    /// Control modifier flag (bit 1).
    #[nativeview_abi(hex)]
    pub const MOD_CTRL: Self = Self(1 << 1);
    /// Shift modifier flag (bit 2).
    #[nativeview_abi(hex)]
    pub const MOD_SHIFT: Self = Self(1 << 2);
    /// Alt / Option modifier flag (bit 3).
    #[nativeview_abi(hex)]
    pub const MOD_ALT: Self = Self(1 << 3);
    /// Key auto-repeat flag (bit 4).
    #[nativeview_abi(hex)]
    pub const MOD_REPEAT: Self = Self(1 << 4);
    /// Combined keyboard/pointer modifier bitmask (`bits 0..=4`).
    #[nativeview_abi(skip)]
    pub const MOD_MASK: Self = Self(0x1F);
    /// Bit shift for pointer button index (`bits 8..=10`).
    pub const BUTTON_SHIFT: u32 = 8;
    /// Bitmask for pointer button index (`bits 8..=10`).
    #[nativeview_abi(hex)]
    pub const BUTTON_MASK: Self = Self(0x07 << 8);
    /// Pointer capture active flag (bit 11).
    #[nativeview_abi(hex)]
    pub const CAPTURE: Self = Self(1 << 11);
    /// IME composition active flag (bit 12).
    #[nativeview_abi(hex)]
    pub const COMPOSING: Self = Self(1 << 12);
    /// Target-only (non-bubbling) dispatch flag (bit 13, e.g. DOM `close` / `toggle`).
    #[nativeview_abi(hex)]
    pub const NO_BUBBLE: Self = Self(1 << 13);
    /// Visible keyboard/text-entry focus modality flag (`:focus-visible`, bit 14).
    #[nativeview_abi(hex)]
    pub const FOCUS_VISIBLE: Self = Self(1 << 14);
    /// Key event originated while focus was inside an editable text control (bit 15).
    #[nativeview_abi(hex)]
    pub const IN_TEXT_INPUT: Self = Self(1 << 15);
    /// Ingress-validated flag: `NvEvent::bytes` slice is valid UTF-8 (bit 16).
    #[nativeview_abi(hex)]
    pub const UTF8_BYTES: Self = Self(1 << 16);
    /// Ingress-validated flag: `payload[1]` holds `0..=16` inline UTF-8 key length in `payload[2..6]` (bit 17).
    #[nativeview_abi(hex)]
    pub const INLINE_KEY_UTF8: Self = Self(1 << 17);
    /// Ingress-validated flag: `payload[0]` holds custom event name byte length prefixing `bytes` (bit 18).
    #[nativeview_abi(hex)]
    pub const CUSTOM_NAMED: Self = Self(1 << 18);
    /// Ingress-validated flag: `payload[1]` splits `bytes` into UTF-8 `[key, code]` for keys `> 16 B` (bit 19).
    #[nativeview_abi(hex)]
    pub const KEY_SPLIT_BYTES: Self = Self(1 << 19);
    /// Pointer event `payload[4..6]` carries target-local normalized `(norm_x, norm_y)` (bit 20).
    #[nativeview_abi(hex)]
    pub const TARGET_LOCAL_NORM: Self = Self(1 << 20);
    /// Untargeted host pointer sample (`node = NULL`) the core pointer-resolution stage hit-tests,
    /// tracks and turns into targeted events (bit 21).
    #[nativeview_abi(hex)]
    pub const RAW_POINTER: Self = Self(1 << 21);
    /// Ingress-validated flag: `bytes` holds one `NvPointerExt` record plus its coalesced
    /// `NvPointerSample`s (bit 22).
    #[nativeview_abi(hex)]
    pub const POINTER_EXT: Self = Self(1 << 22);
}

const _: () = {
    let existing = EventFlags::MOD_MASK.0
        | EventFlags::BUTTON_MASK.0
        | EventFlags::CAPTURE.0
        | EventFlags::COMPOSING.0
        | EventFlags::NO_BUBBLE.0
        | EventFlags::UTF8_BYTES.0
        | EventFlags::INLINE_KEY_UTF8.0
        | EventFlags::CUSTOM_NAMED.0
        | EventFlags::KEY_SPLIT_BYTES.0;
    let added = EventFlags::FOCUS_VISIBLE.0
        | EventFlags::IN_TEXT_INPUT.0
        | EventFlags::TARGET_LOCAL_NORM.0
        | EventFlags::RAW_POINTER.0
        | EventFlags::POINTER_EXT.0;
    assert!(
        (existing & added) == 0,
        "FOCUS_VISIBLE / IN_TEXT_INPUT / TARGET_LOCAL_NORM must not overlap existing EventFlags bits"
    );
    assert!((EventFlags::FOCUS_VISIBLE.0 & EventFlags::IN_TEXT_INPUT.0) == 0);
    assert!((EventFlags::FOCUS_VISIBLE.0 & EventFlags::TARGET_LOCAL_NORM.0) == 0);
    assert!((EventFlags::IN_TEXT_INPUT.0 & EventFlags::TARGET_LOCAL_NORM.0) == 0);
    assert!(core::mem::size_of::<NvEvent>() == NV_EVENT_SIZE);
};

impl EventFlags {
    const INTERNAL_FRAMING_MASK: u32 = Self::UTF8_BYTES.0
        | Self::INLINE_KEY_UTF8.0
        | Self::CUSTOM_NAMED.0
        | Self::KEY_SPLIT_BYTES.0;

    /// Packs keyboard modifier booleans and repeat flag into [`EventFlags`].
    #[inline(always)]
    pub const fn from_modifiers(
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
        repeat: bool,
    ) -> Self {
        Self(
            (if meta { Self::MOD_META.0 } else { 0 })
                | (if ctrl { Self::MOD_CTRL.0 } else { 0 })
                | (if shift { Self::MOD_SHIFT.0 } else { 0 })
                | (if alt { Self::MOD_ALT.0 } else { 0 })
                | (if repeat { Self::MOD_REPEAT.0 } else { 0 }),
        )
    }

    /// Returns a copy with pointer button index (`0..=7`) encoded in [`Self::BUTTON_MASK`].
    #[inline(always)]
    pub const fn with_pointer_button(self, button: u8) -> Self {
        Self((self.0 & !Self::BUTTON_MASK.0) | (((button as u32) & 0x07) << Self::BUTTON_SHIFT))
    }

    /// Extracts the 3-bit pointer button index (`0` = primary, `1` = auxiliary, `2` = secondary).
    #[inline(always)]
    pub const fn pointer_button(self) -> u8 {
        ((self.0 & Self::BUTTON_MASK.0) >> Self::BUTTON_SHIFT) as u8
    }

    /// Returns `true` when Meta / Command modifier is held.
    #[inline(always)]
    pub const fn meta(self) -> bool {
        self.contains(Self::MOD_META)
    }

    /// Returns `true` when Control modifier is held.
    #[inline(always)]
    pub const fn ctrl(self) -> bool {
        self.contains(Self::MOD_CTRL)
    }

    /// Returns `true` when Shift modifier is held.
    #[inline(always)]
    pub const fn shift(self) -> bool {
        self.contains(Self::MOD_SHIFT)
    }

    /// Returns `true` when Alt / Option modifier is held.
    #[inline(always)]
    pub const fn alt(self) -> bool {
        self.contains(Self::MOD_ALT)
    }

    /// Returns `true` when this key event is an OS auto-repeat.
    #[inline(always)]
    pub const fn repeat(self) -> bool {
        self.contains(Self::MOD_REPEAT)
    }

    /// Returns `true` when either Meta/Command or Control is held.
    #[inline(always)]
    pub const fn has_primary_modifier(self) -> bool {
        self.meta() || self.ctrl()
    }

    /// Returns `true` when pointer capture is active ([`Self::CAPTURE`]).
    #[inline(always)]
    pub const fn is_capture(self) -> bool {
        self.contains(Self::CAPTURE)
    }

    /// Returns `true` when an IME composition session is active ([`Self::COMPOSING`]).
    #[inline(always)]
    pub const fn is_composing(self) -> bool {
        self.contains(Self::COMPOSING)
    }

    /// Returns `true` when `:focus-visible` modality applies ([`Self::FOCUS_VISIBLE`]).
    #[inline(always)]
    pub const fn focus_visible(self) -> bool {
        self.contains(Self::FOCUS_VISIBLE)
    }

    /// Returns `true` when focus is inside an editable text input ([`Self::IN_TEXT_INPUT`]).
    #[inline(always)]
    pub const fn in_text_input(self) -> bool {
        self.contains(Self::IN_TEXT_INPUT)
    }

    /// Returns `true` when `payload[4..6]` carries normalized target-local coordinates.
    #[inline(always)]
    pub const fn has_target_local_norm(self) -> bool {
        self.contains(Self::TARGET_LOCAL_NORM)
    }

    /// `false` when the event targets its node only ([`Self::NO_BUBBLE`]); unset events bubble.
    #[inline(always)]
    pub const fn bubbles(self) -> bool {
        !self.contains(Self::NO_BUBBLE)
    }

    /// Sets or clears [`Self::NO_BUBBLE`].
    #[inline(always)]
    pub const fn with_bubbles(self, bubbles: bool) -> Self {
        if bubbles {
            Self(self.0 & !Self::NO_BUBBLE.0)
        } else {
            Self(self.0 | Self::NO_BUBBLE.0)
        }
    }

    /// Clears internal byte-framing flags (`UTF8_BYTES`, `INLINE_KEY_UTF8`, `CUSTOM_NAMED`, `KEY_SPLIT_BYTES`).
    #[inline(always)]
    pub const fn without_internal_framing(self) -> Self {
        Self(self.0 & !Self::INTERNAL_FRAMING_MASK)
    }

    /// Returns `true` iff `bytes` carries a plain UTF-8 text payload (and NOT inline key physical
    /// `code`, split key `[key, code]`, or `CUSTOM_NAMED` `[name, data]`).
    #[inline(always)]
    pub const fn has_utf8_text(self) -> bool {
        (self.0 & Self::INTERNAL_FRAMING_MASK) == Self::UTF8_BYTES.0
    }
}

/// Events emitted by the `Interaction` table (`nv.interaction`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[nativeview_abi(name = "NvInteractionEvent", c_prefix = "NV_INTERACTION_EVENT_")]
pub enum InteractionEvent {
    /// Primary activation / click gesture.
    Press = 0,
    /// Context-menu request: secondary click, touch long press, or the Menu / Shift+F10 key.
    ContextMenu = 1,
    /// Node acquired keyboard focus.
    Focus = 2,
    /// Node lost keyboard focus.
    Blur = 3,
    /// Keyboard key pressed down.
    KeyDown = 4,
    /// Keyboard key released.
    KeyUp = 5,
    /// Pointer contact or button pressed down.
    PointerDown = 6,
    /// Pointer moved while hovering or dragging.
    PointerMove = 7,
    /// Pointer contact or button released.
    PointerUp = 8,
    /// Pointer entered this node's bounds (non-bubbling).
    PointerEnter = 9,
    /// Pointer left this node's bounds (non-bubbling).
    PointerLeave = 10,
    /// Mouse wheel or trackpad scroll delta event.
    Wheel = 11,
    /// Pointer contact cancelled by the OS or gesture arena.
    PointerCancel = 12,
    /// The pointer's capture target became this node (W3C `gotpointercapture`, non-bubbling).
    GotPointerCapture = 13,
    /// This node lost the pointer's capture (W3C `lostpointercapture`, non-bubbling).
    LostPointerCapture = 14,
    /// OS trackpad pinch-zoom sample (`[x, y, scale_delta, phase]`, see `NvTrackpadPhase`).
    Magnify = 15,
    /// OS trackpad two-finger rotation sample (`[x, y, delta_rad, phase]`, clockwise-positive).
    Rotate = 16,
}

/// Events emitted by the `Scroll` table (`nv.scroll`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[nativeview_abi(name = "NvScrollEvent", c_prefix = "NV_SCROLL_EVENT_")]
pub enum ScrollEvent {
    /// Scroll container offset or content size updated.
    Scroll = 0,
    /// Scroll container settled onto a scroll-snap target.
    Snap = 1,
    /// Speculative content rect `(x, y, width, height)` to pre-mount without moving scroll offset.
    /// Vertical/LTR spans `[0, +∞)` → `(origin.max(0), (origin + extent).max(0))` (`end > start`).
    /// RTL matches [`Self::Scroll`]: negative `origin < 0` spans `(-∞, 0]` → `((-(origin + extent)).max(0), (-origin).max(0))`; `origin >= 0` maps to `(origin, origin + extent)`.
    Prepare = 2,
}

/// Events emitted by the `Layout` table (`nv.layout`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[nativeview_abi(name = "NvLayoutEvent", c_prefix = "NV_LAYOUT_EVENT_")]
pub enum LayoutEvent {
    /// Resolved node box geometry `(x, y, width, height)` changed after layout.
    Layout = 0,
    /// Resolved node box size `(width, height)` changed (skips pure `(x, y)` shifts on native
    /// and skips `getBoundingClientRect` readbacks on Web).
    Resize = 1,
}

/// Events emitted by the `DragDrop` table (`nv.drag_drop`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[nativeview_abi(name = "NvDragDropEvent", c_prefix = "NV_DRAG_DROP_EVENT_")]
pub enum DragDropEvent {
    /// Drag operation initiated from a draggable source node.
    DragStart = 0,
    /// Active drag cursor moved.
    DragMove = 1,
    /// Drag operation ended (dropped or cancelled).
    DragEnd = 2,
    /// Dragged pointer entered a drop target node.
    DragEnter = 3,
    /// Dragged pointer hovered over a drop target node.
    DragOver = 4,
    /// Dragged pointer left a drop target node.
    DragLeave = 5,
    /// Drag payload dropped onto a target node.
    Drop = 6,
}

/// Byte span inside an [`NvEventBatch`] byte arena (8 bytes, pointer-free).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvAbi)]
#[nativeview_abi(size = 8)]
pub struct RawEventBytes {
    /// Starting byte offset into [`NvEventBatch::bytes`].
    #[nativeview_abi(offset = 0)]
    pub offset: ArenaOffset,
    /// Byte length of this event's variable payload.
    #[nativeview_abi(offset = 4)]
    pub len: ByteLen,
}

impl RawEventBytes {
    /// Empty span (`offset = 0`, `len = 0`).
    pub const EMPTY: Self = Self {
        offset: ArenaOffset::ZERO,
        len: ByteLen::ZERO,
    };

    /// Creates a span from an arena `offset` and `len`.
    #[inline(always)]
    pub const fn new(offset: ArenaOffset, len: ByteLen) -> Self {
        Self { offset, len }
    }

    /// Returns `true` when `len == 0`.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len.raw() == 0
    }
}

/// Uniform, pointer-free 64-byte event record (one CPU cache line; identical field offsets on
/// 64-bit, 32-bit ARMv7/i686, and `wasm32`).
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvAbi)]
#[nativeview_abi(size = 64)]
pub struct NvEvent {
    /// Monotonic event timestamp in microseconds.
    #[nativeview_abi(offset = 0)]
    pub timestamp: TimestampUs,
    /// Owning table key (`NV_TABLE_*` or module table key).
    #[nativeview_abi(offset = 8)]
    pub table: TableKey,
    /// Target surface identifier.
    #[nativeview_abi(offset = 16)]
    pub surface: SurfaceId,
    /// Target node identifier (`NodeId::NULL` for raw untargeted pointer samples).
    #[nativeview_abi(offset = 20)]
    pub node: NodeId,
    /// Table-scoped event discriminant (`EventId`).
    #[nativeview_abi(offset = 24)]
    pub event: EventId,
    /// Event modifiers, buttons, and framing bitflags.
    #[nativeview_abi(offset = 28)]
    pub flags: EventFlags,
    /// Six inline 32-bit payload words (coordinates, key bytes, drag metadata, etc.).
    #[nativeview_abi(offset = 32)]
    pub payload: [Word; 6],
    /// Optional variable-length payload span inside [`NvEventBatch::bytes`].
    #[nativeview_abi(offset = 56)]
    pub bytes: RawEventBytes,
}

impl NvEvent {
    /// Creates an [`NvEvent`] with empty flags, zeroed payload words, and no trailing bytes.
    #[inline(always)]
    pub const fn new(
        table: TableKey,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: EventId,
    ) -> Self {
        Self {
            timestamp,
            table,
            surface,
            node,
            event,
            flags: EventFlags::EMPTY,
            payload: [0; 6],
            bytes: RawEventBytes::EMPTY,
        }
    }

    /// Sets [`Self::flags`] and returns `self`.
    #[inline(always)]
    pub const fn with_flags(mut self, flags: EventFlags) -> Self {
        self.flags = flags;
        self
    }

    /// Sets [`Self::payload`] and returns `self`.
    #[inline(always)]
    pub const fn with_payload(mut self, payload: [Word; 6]) -> Self {
        self.payload = payload;
        self
    }

    /// Sets [`Self::bytes`] and returns `self`.
    #[inline(always)]
    pub const fn with_bytes(mut self, bytes: RawEventBytes) -> Self {
        self.bytes = bytes;
        self
    }

    /// Reinterprets `payload[idx]` as an IEEE 754 `f32`.
    #[inline(always)]
    pub const fn payload_f32(&self, idx: usize) -> f32 {
        f32::from_bits(self.payload[idx])
    }

    /// Reads `payload[idx]` as a `u32`.
    #[inline(always)]
    pub const fn payload_u32(&self, idx: usize) -> u32 {
        self.payload[idx]
    }

    /// Reads a little-endian `u64` spanning `payload[idx..idx + 2]`.
    #[inline(always)]
    pub const fn payload_u64(&self, idx: usize) -> u64 {
        (self.payload[idx] as u64) | ((self.payload[idx + 1] as u64) << 32)
    }

    /// Reads a little-endian `f64` spanning `payload[idx..idx + 2]`.
    #[inline(always)]
    pub const fn payload_f64(&self, idx: usize) -> f64 {
        f64::from_bits(self.payload_u64(idx))
    }

    /// Writes a little-endian `u64` across `payload[idx..idx + 2]`.
    #[inline(always)]
    pub fn set_payload_u64(&mut self, idx: usize, v: u64) {
        self.payload[idx] = v as u32;
        self.payload[idx + 1] = (v >> 32) as u32;
    }

    /// Writes a little-endian `f64` across `payload[idx..idx + 2]`.
    #[inline(always)]
    pub fn set_payload_f64(&mut self, idx: usize, v: f64) {
        self.set_payload_u64(idx, v.to_bits());
    }

    /// Packs a UTF-8 key string (`<= 16` bytes) inline into `payload[1..6]`, returning `false` if too long.
    #[inline]
    pub fn pack_inline_key(payload: &mut [Word; 6], key: &str) -> bool {
        let bytes = key.as_bytes();
        if bytes.len() > NV_EVENT_INLINE_KEY_CAP {
            return false;
        }
        let mut buf = [0u8; NV_EVENT_INLINE_KEY_CAP];
        buf[..bytes.len()].copy_from_slice(bytes);
        payload[1] = bytes.len() as u32;
        payload[2] = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        payload[3] = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        payload[4] = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        payload[5] = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
        true
    }

    /// Views this 64-byte POD event record as raw little-endian bytes.
    #[inline(always)]
    pub const fn as_bytes(&self) -> &[u8; NV_EVENT_SIZE] {
        // SAFETY: `NvEvent` is `#[repr(C, align(64))]`, exactly 64 bytes with zero uninitialized
        // padding bytes (8+8+4+4+4+4+24+8 = 64), and alignment 64 >= 1.
        unsafe { &*(self as *const Self).cast::<[u8; NV_EVENT_SIZE]>() }
    }
}

/// Zero-copy FFI event batch pairing a contiguous [`NvEvent`] array with its shared byte arena
/// (24 bytes on 64-bit, 16 bytes on 32-bit, zero implicit padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvEventBatch {
    /// Pointer to `event_count` contiguous [`NvEvent`] records (null when empty).
    #[nativeview_abi(offset = 0)]
    pub events: *const NvEvent,
    /// Pointer to `bytes_len` shared arena bytes referenced by [`NvEvent::bytes`] (null when empty).
    #[nativeview_abi(offset64 = 8)]
    pub bytes: *const u8,
    /// Number of [`NvEvent`] records in `events`.
    #[nativeview_abi(offset64 = 16)]
    pub event_count: u32,
    /// Byte length of the companion arena at `bytes`.
    #[nativeview_abi(offset64 = 20)]
    pub bytes_len: ByteLen,
}

impl NvEventBatch {
    /// Empty batch with null pointers and zero counts.
    pub const EMPTY: Self = Self {
        events: core::ptr::null(),
        bytes: core::ptr::null(),
        event_count: 0,
        bytes_len: ByteLen::ZERO,
    };

    /// Borrows an [`NvEvent`] slice and companion byte arena as an FFI [`NvEventBatch`].
    #[inline]
    pub const fn from_parts(events: &[NvEvent], bytes: &[u8]) -> Self {
        let event_count = if events.len() > u32::MAX as usize {
            u32::MAX
        } else {
            events.len() as u32
        };
        let bytes_len = if bytes.len() > u32::MAX as usize {
            u32::MAX
        } else {
            bytes.len() as u32
        };
        Self {
            events: if event_count == 0 {
                core::ptr::null()
            } else {
                events.as_ptr()
            },
            bytes: if bytes_len == 0 {
                core::ptr::null()
            } else {
                bytes.as_ptr()
            },
            event_count,
            bytes_len: ByteLen(bytes_len),
        }
    }
}

impl Default for NvEventBatch {
    #[inline(always)]
    fn default() -> Self {
        Self::EMPTY
    }
}
