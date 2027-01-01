//! Typed, `Copy` input samples an installed gesture engine receives: [`PointerSample`] (one raw
//! pointer sample) and [`TrackpadSample`] (one OS trackpad `Magnify` / `Rotate` sample), decoded
//! from validated raw events with zero allocations.

use nativeview_abi::{
    is_raw_pointer_kind, EventFlags, InteractionEvent, NvPointerExt, NvTrackpadPhase, ReprEnum, TimestampUs,
    ValidatedEvent,
};

use crate::tracker::{PointerKey, PointerType};

/// The kind of a raw pointer sample; discriminants equal the matching [`InteractionEvent`]s.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ReprEnum)]
pub enum PointerPhase {
    /// Contact / button pressed.
    Down = 6,
    /// Moved (hovering or pressed).
    Move = 7,
    /// Contact / button released.
    Up = 8,
    /// A hovering pointer left the surface.
    Leave = 10,
    /// The OS cancelled the contact (`NV_POINTER_ID_ALL`: every contact, window blur).
    Cancel = 12,
}

const _: () = assert!(
    PointerPhase::Down as u8 == InteractionEvent::PointerDown as u8
        && PointerPhase::Move as u8 == InteractionEvent::PointerMove as u8
        && PointerPhase::Up as u8 == InteractionEvent::PointerUp as u8
        && PointerPhase::Leave as u8 == InteractionEvent::PointerLeave as u8
        && PointerPhase::Cancel as u8 == InteractionEvent::PointerCancel as u8
);

impl PointerPhase {
    /// The phase of raw pointer kind `kind`.
    #[inline]
    pub const fn from_interaction(kind: InteractionEvent) -> Option<Self> {
        Self::try_from_u8(kind as u8)
    }
}

/// What a node says about a contact that is down. A gesture engine sees every sample before the listeners of the app do,
/// so it is told who else wants the contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactNotice {
    /// The node has the first say and still decides, as a navigator does about a press at its edge. Drags of other nodes
    /// wait for it. Taps and holds do not.
    Deciding,
    /// The node does not want the contact. Whoever waited goes on.
    Declined,
    /// The node dragged first. The contact is out for every recognizer.
    Taken,
    /// The node claimed the contact as it went down, as a slider does. It is out for the gestures around the node.
    Grabbed,
}

/// One raw pointer sample, as the core pointer stage sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerSample {
    /// Device kind + host pointer id.
    pub key: PointerKey,
    /// Sample kind.
    pub phase: PointerPhase,
    /// The button of a `Down` / `Up` (`0` = primary).
    pub button: u8,
    /// Pressed-buttons bitmask after the sample.
    pub buttons: u16,
    /// Surface X in logical px.
    pub x: f32,
    /// Surface Y in logical px.
    pub y: f32,
    /// W3C `isPrimary` (decided by the core pointer table).
    pub primary: bool,
    /// Modifier flags (`MOD_*` bits only).
    pub modifiers: EventFlags,
    /// Monotonic event timestamp.
    pub timestamp: TimestampUs,
    /// Pressure / tilt / contact geometry, when the host reported them.
    pub ext: Option<NvPointerExt>,
}

impl PointerSample {
    /// Decodes raw pointer sample `ev` (`None` for any other event), with `primary` from the
    /// core pointer table.
    pub fn from_event(ev: &ValidatedEvent<'_>, primary: bool) -> Option<Self> {
        if !ev.is_raw_pointer() {
            return None;
        }
        let kind = ev.interaction().filter(|&k| is_raw_pointer_kind(k))?;
        Some(Self {
            key: PointerKey::new(PointerType::try_from_u8(ev.pointer_type())?, ev.pointer_id()),
            phase: PointerPhase::from_interaction(kind)?,
            button: ev.pointer_button(),
            buttons: ev.pointer_buttons(),
            x: ev.x(),
            y: ev.y(),
            primary,
            modifiers: EventFlags(ev.flags().0 & EventFlags::MOD_MASK.0),
            timestamp: ev.timestamp(),
            ext: ev.pointer_ext(),
        })
    }
}

/// The OS trackpad gesture a [`TrackpadSample`] reports; discriminants equal the matching
/// [`InteractionEvent`]s.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ReprEnum)]
pub enum TrackpadGestureKind {
    /// Pinch-zoom: `delta` is a scale multiplier (`> 0`, `1.0` = no change).
    Magnify = 15,
    /// Two-finger rotation: `delta` is clockwise radians.
    Rotate = 16,
}

const _: () = assert!(
    TrackpadGestureKind::Magnify as u8 == InteractionEvent::Magnify as u8
        && TrackpadGestureKind::Rotate as u8 == InteractionEvent::Rotate as u8
);

impl TrackpadGestureKind {
    /// The kind of trackpad interaction `kind`.
    #[inline]
    pub const fn from_interaction(kind: InteractionEvent) -> Option<Self> {
        Self::try_from_u8(kind as u8)
    }
}

/// One OS trackpad gesture sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackpadSample {
    /// Magnify or rotate.
    pub kind: TrackpadGestureKind,
    /// OS gesture phase.
    pub phase: NvTrackpadPhase,
    /// Focal / cursor X in surface logical px.
    pub x: f32,
    /// Focal / cursor Y in surface logical px.
    pub y: f32,
    /// `Magnify`: scale multiplier; `Rotate`: clockwise radians.
    pub delta: f32,
    /// Modifier flags (`MOD_*` bits only).
    pub modifiers: EventFlags,
    /// Monotonic event timestamp.
    pub timestamp: TimestampUs,
}

impl TrackpadSample {
    /// Decodes a validated `Magnify` / `Rotate` sample (raw or targeted).
    pub fn from_event(ev: &ValidatedEvent<'_>) -> Option<Self> {
        let kind = TrackpadGestureKind::from_interaction(ev.interaction()?)?;
        Some(Self {
            kind,
            phase: ev.trackpad_phase()?,
            x: ev.x(),
            y: ev.y(),
            delta: ev.payload_f32(2),
            modifiers: EventFlags(ev.flags().0 & EventFlags::MOD_MASK.0),
            timestamp: ev.timestamp(),
        })
    }
}
