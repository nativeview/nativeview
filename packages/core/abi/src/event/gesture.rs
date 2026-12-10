//! Trackpad gesture input ([`InteractionEvent::Magnify`] / [`InteractionEvent::Rotate`]) and the
//! recognized gesture events of the `nv.gesture` table ([`NV_TABLE_GESTURE`]).
//!
//! **Trackpad samples** share one 6-word payload `[x, y, delta, phase, 0, 0]`: the focal point in
//! surface logical px, the per-sample delta (`Magnify`: a strictly positive scale multiplier, `1.0`
//! = no change; `Rotate`: radians, clockwise-positive like CSS `rotate()`) and an
//! [`NvTrackpadPhase`]. Hosts push them untargeted ([`EventFlags::RAW_POINTER`], `node = NULL`)
//! and the core hit-tests them like a pointer sample.
//!
//! **Gesture events** (`table = NV_TABLE_GESTURE`, `event` = [`GestureEventKind`]) pack
//! `payload[0] = slot | phase << 16 | pointer_count << 24`, the focal point in `payload[1..3]` and
//! three kind-specific words in `payload[3..6]`; a `Pan` may carry one [`NvPanExt`] record in
//! `bytes`, a `StateChange` its recognizer's contacts as [`NvGestureTouch`] records, a `Custom`
//! event any bytes.

use nativeview_abi_macros::{EventEnum, NvAbi, ReprEnum};

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{
    EventBatchBuf, EventValidationError, InteractionEvent, NvEvent, ValidatedEvent,
    NV_TABLE_GESTURE, NV_TABLE_INTERACTION,
};

nativeview_abi_macros::abi_consts! {
    pub(crate) const GESTURE_ABI_CONSTS;

    /// Byte size of one [`NvPanExt`] record.
    pub const NV_PAN_EXT_SIZE: usize = 16;
    /// Bit shift of the [`NvGesturePhase`] inside a gesture event's `payload[0]`.
    pub const NV_GESTURE_PHASE_SHIFT: u32 = 16;
    /// Bit shift of the active contact count inside a gesture event's `payload[0]`.
    pub const NV_GESTURE_POINTERS_SHIFT: u32 = 24;
    /// Mask of the recognizer slot inside a gesture event's `payload[0]`.
    #[nativeview_abi(hex)]
    pub const NV_GESTURE_SLOT_MASK: u32 = 0xFFFF;
    /// Bit shift of the [`NvGestureTouchPhase`] inside a `StateChange` event's `payload[3]`.
    pub const NV_GESTURE_TOUCH_SHIFT: u32 = 8;
    /// Byte size of one [`NvGestureTouch`] record.
    pub const NV_GESTURE_TOUCH_SIZE: usize = 16;
    /// Maximum [`NvGestureTouch`] records one `StateChange` event carries.
    pub const NV_GESTURE_MAX_TOUCHES: usize = 16;
}

/// Phase of an OS trackpad gesture sample (`payload[3]` of `Magnify` / `Rotate`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_TRACKPAD_PHASE_")]
pub enum NvTrackpadPhase {
    /// The OS gesture began (its first sample may already carry a delta).
    #[default]
    Began = 0,
    /// The gesture continued.
    Changed = 1,
    /// The fingers lifted: the gesture completed.
    Ended = 2,
    /// The OS cancelled the gesture.
    Cancelled = 3,
}

impl NvTrackpadPhase {
    /// `Ended` or `Cancelled`: the gesture is over after this sample.
    #[inline]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled)
    }
}

/// Events emitted by the gesture table (`nv.gesture`), one per recognizer transition.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[nativeview_abi(name = "NvGestureEvent", c_prefix = "NV_GESTURE_EVENT_")]
pub enum GestureEventKind {
    /// Single or multi tap: `[tap_count, pointer_type | button << 8, 0]`.
    Tap = 0,
    /// Long press: `[duration_ms, pointer_type, 0]`.
    LongPress = 1,
    /// Pan: `[translation_x, translation_y, pan_flags]` (+ optional [`NvPanExt`] bytes).
    Pan = 2,
    /// Swipe / fling: `[direction_bits, vx, vy]`.
    Swipe = 3,
    /// Pinch: `[scale, scale_delta, velocity]`.
    Pinch = 4,
    /// Rotation: `[rotation_rad, rotation_delta_rad, velocity_rad_s]`.
    Rotate = 5,
    /// Recognizer state change: `[old_state | touch_phase << 8, new_state, gesture_handle_id]`
    /// (+ the recognizer's contacts as [`NvGestureTouch`] records).
    StateChange = 6,
    /// Custom recognizer: `[word0, word1, word2]` (+ optional bytes).
    Custom = 7,
}

/// Recognizer phase a gesture event reports (`payload[0]` bits 16..=23).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_GESTURE_PHASE_")]
pub enum NvGesturePhase {
    /// The recognizer has not seen a qualifying contact yet.
    #[default]
    Undetermined = 0,
    /// A qualifying contact went down; the activation threshold is not met yet.
    Began = 1,
    /// The activation threshold was met (fires once).
    Active = 2,
    /// A sample moved the active gesture.
    Update = 3,
    /// The gesture completed.
    End = 4,
    /// The recognizer gave up before activating.
    Failed = 5,
    /// The active gesture was interrupted (another gesture, a scroll, the OS, a detach).
    Cancelled = 6,
}

/// The contact change that caused a `StateChange` event (`payload[3]` bits 8..=15): a manual
/// recognizer reports every change of the contacts it tracks.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_GESTURE_TOUCH_")]
pub enum NvGestureTouchPhase {
    /// No contact change (an app command, a deadline, arbitration).
    #[default]
    None = 0,
    /// A contact went down.
    Down = 1,
    /// A contact moved.
    Move = 2,
    /// A contact lifted.
    Up = 3,
    /// The OS or the host cancelled a contact.
    Cancel = 4,
}

/// One contact of a `StateChange` event (16 bytes): its surface position in logical px and its
/// pointer identity.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvGestureTouch {
    /// Surface X in logical px.
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    /// Surface Y in logical px.
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    /// Host pointer id.
    #[nativeview_abi(offset = 8)]
    pub pointer_id: u32,
    /// Pointer device type (`NV_POINTER_TYPE_*`).
    #[nativeview_abi(offset = 12)]
    pub pointer_type: u32,
}

const _: () = assert!(core::mem::size_of::<NvGestureTouch>() == NV_GESTURE_TOUCH_SIZE);

impl NvGestureTouch {
    /// The record's little-endian bytes.
    pub fn to_le_bytes(&self) -> [u8; NV_GESTURE_TOUCH_SIZE] {
        let mut out = [0u8; NV_GESTURE_TOUCH_SIZE];
        let words = [self.x.to_bits(), self.y.to_bits(), self.pointer_id, self.pointer_type];
        for (chunk, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *chunk = w.to_le_bytes();
        }
        out
    }

    /// Decodes a record from exactly [`NV_GESTURE_TOUCH_SIZE`] bytes.
    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        let (words, rest) = bytes.as_chunks::<4>();
        match (words, rest) {
            ([x, y, id, ty], []) => Some(Self {
                x: f32::from_le_bytes(*x),
                y: f32::from_le_bytes(*y),
                pointer_id: u32::from_le_bytes(*id),
                pointer_type: u32::from_le_bytes(*ty),
            }),
            _ => None,
        }
    }

    /// Finite position and a known pointer type.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.pointer_type <= u32::from(crate::NV_POINTER_TYPE_TOUCH)
    }
}

/// Whether `bytes` is a whole number (at most [`NV_GESTURE_MAX_TOUCHES`]) of valid
/// [`NvGestureTouch`] records.
fn valid_touches(bytes: &[u8]) -> bool {
    let (records, rest) = bytes.as_chunks::<NV_GESTURE_TOUCH_SIZE>();
    rest.is_empty()
        && records.len() <= NV_GESTURE_MAX_TOUCHES
        && records.iter().all(|c| NvGestureTouch::from_le_bytes(c).is_some_and(|t| t.is_valid()))
}

/// Pan detail record carried in a `Pan` gesture event's `bytes` (16 bytes, all finite): the
/// per-sample delta and the velocity, in surface logical px and px/s.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvPanExt {
    /// Horizontal delta since the previous pan event.
    #[nativeview_abi(offset = 0)]
    pub dx: f32,
    /// Vertical delta since the previous pan event.
    #[nativeview_abi(offset = 4)]
    pub dy: f32,
    /// Horizontal velocity (px/s).
    #[nativeview_abi(offset = 8)]
    pub vx: f32,
    /// Vertical velocity (px/s).
    #[nativeview_abi(offset = 12)]
    pub vy: f32,
}

const _: () = assert!(core::mem::size_of::<NvPanExt>() == NV_PAN_EXT_SIZE);

impl NvPanExt {
    /// The record's little-endian bytes (the `bytes` span layout).
    pub fn to_le_bytes(&self) -> [u8; NV_PAN_EXT_SIZE] {
        let mut out = [0u8; NV_PAN_EXT_SIZE];
        for (chunk, v) in out.as_chunks_mut::<4>().0.iter_mut().zip([self.dx, self.dy, self.vx, self.vy]) {
            *chunk = v.to_le_bytes();
        }
        out
    }

    /// Decodes a record from exactly [`NV_PAN_EXT_SIZE`] bytes.
    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        let (words, rest) = bytes.as_chunks::<4>();
        match (words, rest) {
            ([dx, dy, vx, vy], []) => Some(Self {
                dx: f32::from_le_bytes(*dx),
                dy: f32::from_le_bytes(*dy),
                vx: f32::from_le_bytes(*vx),
                vy: f32::from_le_bytes(*vy),
            }),
            _ => None,
        }
    }

    /// Every component is finite.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.dx.is_finite() && self.dy.is_finite() && self.vx.is_finite() && self.vy.is_finite()
    }
}

/// Packs a gesture event's `payload[0]`: `slot | phase << 16 | pointer_count << 24`.
#[inline]
pub const fn gesture_word0(slot: u16, phase: NvGesturePhase, pointer_count: u8) -> u32 {
    (slot as u32) | ((phase as u32) << NV_GESTURE_PHASE_SHIFT) | ((pointer_count as u32) << NV_GESTURE_POINTERS_SHIFT)
}

/// Whether `kind` is an OS trackpad gesture sample (`Magnify` / `Rotate`).
#[inline]
pub const fn is_trackpad_kind(kind: InteractionEvent) -> bool {
    matches!(kind, InteractionEvent::Magnify | InteractionEvent::Rotate)
}

const FRAMING: u32 = EventFlags::UTF8_BYTES.0
    | EventFlags::INLINE_KEY_UTF8.0
    | EventFlags::CUSTOM_NAMED.0
    | EventFlags::KEY_SPLIT_BYTES.0
    | EventFlags::TARGET_LOCAL_NORM.0
    | EventFlags::POINTER_EXT.0;

/// Ingress checks of a trackpad sample and of an `nv.gesture` event (called by
/// `validate_one_event` with the event's `bytes`).
pub(super) fn validate_gesture_event(index: usize, ev: &NvEvent, slice: &[u8]) -> Result<(), EventValidationError> {
    if ev.table == NV_TABLE_GESTURE {
        return validate_emitted(index, ev, slice);
    }
    let trackpad = (ev.table == NV_TABLE_INTERACTION)
        .then(|| InteractionEvent::from_event_id(ev.event))
        .flatten()
        .filter(|&k| is_trackpad_kind(k));
    let Some(kind) = trackpad else {
        return Ok(());
    };
    let delta = ev.payload_f32(2);
    let delta_ok = delta.is_finite() && (kind == InteractionEvent::Rotate || delta > 0.0);
    let raw_ok = !ev.flags.contains(EventFlags::RAW_POINTER) || NodeId::from_raw_or_null(ev.node.raw()).is_null();
    let ok = ev.payload_f32(0).is_finite()
        && ev.payload_f32(1).is_finite()
        && delta_ok
        && NvTrackpadPhase::try_from_u8(ev.payload[3] as u8).is_some()
        && ev.payload[3] >> 8 == 0
        && ev.payload[4] == 0
        && ev.payload[5] == 0
        && ev.flags.0 & FRAMING == 0
        && slice.is_empty()
        && raw_ok;
    if ok { Ok(()) } else { Err(EventValidationError::InvalidTrackpad { index }) }
}

fn validate_emitted(index: usize, ev: &NvEvent, slice: &[u8]) -> Result<(), EventValidationError> {
    let finite = |words: core::ops::Range<usize>| words.into_iter().all(|i| ev.payload_f32(i).is_finite());
    let phase_word = |i: usize| ev.payload[i] >> 8 == 0 && NvGesturePhase::try_from_u8(ev.payload[i] as u8).is_some();
    let kind_ok = match GestureEventKind::from_event_id(ev.event) {
        None => false,
        Some(GestureEventKind::Tap | GestureEventKind::LongPress) => ev.payload[5] == 0 && slice.is_empty(),
        Some(GestureEventKind::Pan) => {
            finite(3..5) && (slice.is_empty() || NvPanExt::from_le_bytes(slice).is_some_and(|p| p.is_valid()))
        }
        Some(GestureEventKind::Swipe) => finite(4..6) && slice.is_empty(),
        Some(GestureEventKind::Pinch | GestureEventKind::Rotate) => finite(3..6) && slice.is_empty(),
        Some(GestureEventKind::StateChange) => {
            let from = ev.payload[3] & !(0xFF << NV_GESTURE_TOUCH_SHIFT);
            let touch = (ev.payload[3] >> NV_GESTURE_TOUCH_SHIFT) as u8;
            from >> 8 == 0
                && NvGesturePhase::try_from_u8(from as u8).is_some()
                && NvGestureTouchPhase::try_from_u8(touch).is_some()
                && phase_word(4)
                && valid_touches(slice)
        }
        Some(GestureEventKind::Custom) => true,
    };
    let ok = kind_ok
        && NvGesturePhase::try_from_u8((ev.payload[0] >> NV_GESTURE_PHASE_SHIFT) as u8).is_some()
        && finite(1..3)
        && ev.flags.0 & (FRAMING | EventFlags::RAW_POINTER.0) == 0;
    if ok { Ok(()) } else { Err(EventValidationError::InvalidGesture { index }) }
}

impl ValidatedEvent<'_> {
    /// An untargeted host trackpad sample the core resolves ([`EventFlags::RAW_POINTER`] on a
    /// `Magnify` / `Rotate`).
    #[inline]
    pub fn is_raw_trackpad(&self) -> bool {
        self.is_raw_pointer() && self.interaction().is_some_and(is_trackpad_kind)
    }

    /// The [`NvTrackpadPhase`] of a `Magnify` / `Rotate` sample.
    #[inline]
    pub fn trackpad_phase(&self) -> Option<NvTrackpadPhase> {
        self.interaction()
            .filter(|&k| is_trackpad_kind(k))
            .and_then(|_| NvTrackpadPhase::try_from_u8(self.payload_u32(3) as u8))
    }

    /// The scale multiplier of a `Magnify` sample (`> 0`, `1.0` = no change).
    #[inline]
    pub fn trackpad_scale_delta(&self) -> Option<f32> {
        (self.interaction() == Some(InteractionEvent::Magnify)).then(|| self.payload_f32(2))
    }

    /// The clockwise rotation (radians) of a `Rotate` sample.
    #[inline]
    pub fn trackpad_rotation_delta(&self) -> Option<f32> {
        (self.interaction() == Some(InteractionEvent::Rotate)).then(|| self.payload_f32(2))
    }

    /// Decodes a [`GestureEventKind`] when `table == NV_TABLE_GESTURE`.
    #[inline]
    pub fn gesture_event(&self) -> Option<GestureEventKind> {
        self.as_event(NV_TABLE_GESTURE)
    }

    /// The recognizer slot of a gesture event (`payload[0]` bits 0..=15).
    #[inline]
    pub fn gesture_slot(&self) -> Option<u16> {
        self.gesture_event().map(|_| (self.payload_u32(0) & NV_GESTURE_SLOT_MASK) as u16)
    }

    /// The [`NvGesturePhase`] of a gesture event (`payload[0]` bits 16..=23).
    #[inline]
    pub fn gesture_phase(&self) -> Option<NvGesturePhase> {
        self.gesture_event()
            .and_then(|_| NvGesturePhase::try_from_u8((self.payload_u32(0) >> NV_GESTURE_PHASE_SHIFT) as u8))
    }

    /// The active contact count of a gesture event (`payload[0]` bits 24..=31).
    #[inline]
    pub fn gesture_pointer_count(&self) -> Option<u8> {
        self.gesture_event().map(|_| (self.payload_u32(0) >> NV_GESTURE_POINTERS_SHIFT) as u8)
    }

    /// The contact change behind a `StateChange` event (`payload[3]` bits 8..=15).
    #[inline]
    pub fn gesture_touch_phase(&self) -> Option<NvGestureTouchPhase> {
        (self.gesture_event() == Some(GestureEventKind::StateChange))
            .then(|| NvGestureTouchPhase::try_from_u8((self.payload_u32(3) >> NV_GESTURE_TOUCH_SHIFT) as u8))
            .flatten()
    }

    /// The [`NvGestureTouch`] records of a `StateChange` event (none for any other event).
    #[inline]
    pub fn gesture_touches(&self) -> impl Iterator<Item = NvGestureTouch> + '_ {
        let bytes = if self.gesture_event() == Some(GestureEventKind::StateChange) { self.bytes() } else { &[] };
        bytes.as_chunks::<NV_GESTURE_TOUCH_SIZE>().0.iter().filter_map(|c| NvGestureTouch::from_le_bytes(c))
    }

    /// The [`NvPanExt`] record of a `Pan` gesture event that carries one.
    #[inline]
    pub fn pan_ext(&self) -> Option<NvPanExt> {
        (self.gesture_event() == Some(GestureEventKind::Pan))
            .then(|| NvPanExt::from_le_bytes(self.bytes()))
            .flatten()
    }
}

/// Input fields for pushing an untargeted raw trackpad sample (`node = NULL`, `RAW_POINTER`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawTrackpadInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Focal / cursor X in surface logical px.
    pub x: f32,
    /// Focal / cursor Y in surface logical px.
    pub y: f32,
    /// `Magnify`: scale multiplier (`> 0`); `Rotate`: clockwise radians.
    pub delta: f32,
    /// OS gesture phase.
    pub phase: NvTrackpadPhase,
    /// Modifier flags (`MOD_*`); framing and pointer bits are cleared.
    pub flags: EventFlags,
}

/// Input fields for pushing one recognized gesture event (`NV_TABLE_GESTURE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Node the recognizer belongs to.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Gesture event kind.
    pub kind: GestureEventKind,
    /// Recognizer slot within the node's gesture graph.
    pub slot: u16,
    /// Recognizer phase.
    pub phase: NvGesturePhase,
    /// Active contact count.
    pub pointer_count: u8,
    /// Focal / pointer X in surface logical px.
    pub x: f32,
    /// Focal / pointer Y in surface logical px.
    pub y: f32,
    /// Kind-specific `payload[3..6]` words (see [`GestureEventKind`]).
    pub words: [u32; 3],
    /// Modifier flags (`MOD_*`).
    pub flags: EventFlags,
}

impl EventBatchBuf {
    /// Pushes an untargeted raw `Magnify` / `Rotate` sample (`kind`) for the core trackpad stage.
    pub fn try_push_trackpad_raw(
        &mut self,
        kind: InteractionEvent,
        input: RawTrackpadInput,
    ) -> Result<(), EventValidationError> {
        if !is_trackpad_kind(kind) {
            return Err(EventValidationError::InvalidTrackpad { index: self.len() });
        }
        let flags = EventFlags(input.flags.0 & EventFlags::MOD_MASK.0).union(EventFlags::RAW_POINTER);
        let ev = NvEvent::new(NV_TABLE_INTERACTION, input.surface, NodeId::NULL, input.timestamp, kind.event_id())
            .with_payload([input.x.to_bits(), input.y.to_bits(), input.delta.to_bits(), input.phase as u32, 0, 0])
            .with_flags(flags);
        self.try_push_raw(ev, &[])
    }

    /// Pushes a raw trackpad pinch sample (`input.delta`: scale multiplier); an invalid sample is
    /// dropped.
    #[inline]
    pub fn push_magnify_raw(&mut self, input: RawTrackpadInput) {
        let _ = self.try_push_trackpad_raw(InteractionEvent::Magnify, input);
    }

    /// Pushes a raw trackpad rotation sample (`input.delta`: clockwise radians); an invalid sample
    /// is dropped.
    #[inline]
    pub fn push_rotate_raw(&mut self, input: RawTrackpadInput) {
        let _ = self.try_push_trackpad_raw(InteractionEvent::Rotate, input);
    }

    /// Pushes the targeted event resolved from raw trackpad sample `raw`: its payload and
    /// modifiers, delivered to `target` with `extra` flags (`RAW_POINTER` cleared).
    pub fn try_push_resolved_trackpad(
        &mut self,
        raw: &ValidatedEvent<'_>,
        target: NodeId,
        extra: EventFlags,
    ) -> Result<(), EventValidationError> {
        if !raw.is_raw_trackpad() {
            return Err(EventValidationError::InvalidTrackpad { index: self.len() });
        }
        let r = raw.raw();
        let flags = EventFlags((r.flags.0 | extra.0) & !(FRAMING | EventFlags::RAW_POINTER.0));
        let ev = NvEvent::new(NV_TABLE_INTERACTION, raw.surface(), target, r.timestamp, r.event)
            .with_payload(r.payload)
            .with_flags(flags);
        self.try_push_raw(ev, &[])
    }

    /// Pushes one recognized gesture event, with an [`NvPanExt`] record in `bytes` when `pan` is
    /// set (`Pan` events only).
    pub fn try_push_gesture(&mut self, input: GestureEventInput, pan: Option<NvPanExt>) -> Result<(), EventValidationError> {
        match pan {
            Some(p) => self.push_gesture_bytes(input, &p.to_le_bytes()),
            None => self.push_gesture_bytes(input, &[]),
        }
    }

    /// Pushes one `StateChange` event carrying the recognizer's contacts (`input.kind` must be
    /// [`GestureEventKind::StateChange`], at most [`NV_GESTURE_MAX_TOUCHES`] contacts; zero
    /// allocations once the batch is warm).
    pub fn try_push_gesture_touches(&mut self, input: GestureEventInput, touches: &[NvGestureTouch]) -> Result<(), EventValidationError> {
        if input.kind != GestureEventKind::StateChange || touches.len() > NV_GESTURE_MAX_TOUCHES {
            return Err(EventValidationError::InvalidGesture { index: self.len() });
        }
        let mut buf = [0u8; NV_GESTURE_MAX_TOUCHES * NV_GESTURE_TOUCH_SIZE];
        for (chunk, t) in buf.as_chunks_mut::<NV_GESTURE_TOUCH_SIZE>().0.iter_mut().zip(touches) {
            *chunk = t.to_le_bytes();
        }
        self.push_gesture_bytes(input, &buf[..touches.len() * NV_GESTURE_TOUCH_SIZE])
    }

    /// Pushes one `Custom` recognizer event carrying `bytes` (`input.kind` must be
    /// [`GestureEventKind::Custom`]).
    pub fn try_push_gesture_custom(&mut self, input: GestureEventInput, bytes: &[u8]) -> Result<(), EventValidationError> {
        if input.kind != GestureEventKind::Custom {
            return Err(EventValidationError::InvalidGesture { index: self.len() });
        }
        self.push_gesture_bytes(input, bytes)
    }

    fn push_gesture_bytes(&mut self, input: GestureEventInput, bytes: &[u8]) -> Result<(), EventValidationError> {
        let [w3, w4, w5] = input.words;
        let ev = NvEvent::new(NV_TABLE_GESTURE, input.surface, input.node, input.timestamp, input.kind.event_id())
            .with_payload([
                gesture_word0(input.slot, input.phase, input.pointer_count),
                input.x.to_bits(),
                input.y.to_bits(),
                w3,
                w4,
                w5,
            ])
            .with_flags(EventFlags(input.flags.0 & EventFlags::MOD_MASK.0));
        self.try_push_raw(ev, bytes)
    }
}
