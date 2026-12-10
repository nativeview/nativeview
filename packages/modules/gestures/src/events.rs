//! Typed, `Copy` gesture events and their zero-allocation encoding into the 64-byte
//! `NV_TABLE_GESTURE` `NvEvent` (`payload[0] = slot | phase << 16 | pointer_count << 24`, focal
//! point in `payload[1..3]`, three kind words in `payload[3..6]`, an `NvPanExt` record in the
//! `bytes` of a pan event, the tracked contacts in the `bytes` of a manual recognizer's
//! `StateChange`).
//!
//! `pointer_count` counts the contacts the recognizer tracks (a releasing contact included). A
//! pinch or rotation with `0` contacts is a trackpad gesture.

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventValidationError, GestureEventInput, GestureEventKind, NodeId,
    NV_GESTURE_TOUCH_SHIFT, NvGesturePhase, NvGestureTouch, NvGestureTouchPhase, NvPanExt,
    SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey, PointerType};

use crate::config::SwipeDirection;
use crate::custom::CustomGesturePayload;
use crate::handle::GestureHandle;

/// Where an event goes: surface, node and the recognizer's slot in the node's graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureTarget {
    /// Surface.
    pub surface: SurfaceId,
    /// Node whose graph holds the recognizer.
    pub node: NodeId,
    /// The recognizer's leaf index.
    pub slot: u16,
}

/// Fields every gesture event shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureCommon {
    /// Recognizer phase.
    pub phase: NvGesturePhase,
    /// Focal / pointer x (surface logical dp).
    pub x: f32,
    /// Focal / pointer y (surface logical dp).
    pub y: f32,
    /// Tracked contacts, a releasing one included (`0`: a trackpad gesture, or a gesture that
    /// completes after its contacts lifted, like a tap that waited for a double-tap window).
    pub pointer_count: u8,
    /// Modifier keys (`MOD_*`).
    pub modifiers: EventFlags,
    /// Event time.
    pub timestamp: TimestampUs,
}

impl GestureCommon {
    fn input(
        &self,
        t: GestureTarget,
        kind: GestureEventKind,
        words: [u32; 3],
    ) -> GestureEventInput {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        GestureEventInput {
            surface: t.surface,
            node: t.node,
            timestamp: self.timestamp,
            kind,
            slot: t.slot,
            phase: self.phase,
            pointer_count: self.pointer_count,
            x: finite(self.x),
            y: finite(self.y),
            words,
            flags: self.modifiers,
        }
    }

    fn decode(ev: &ValidatedEvent<'_>, kind: GestureEventKind) -> Option<Self> {
        (ev.gesture_event()? == kind).then_some(())?;
        Some(Self {
            phase: ev.gesture_phase()?,
            x: ev.payload_f32(1),
            y: ev.payload_f32(2),
            pointer_count: ev.gesture_pointer_count()?,
            modifiers: EventFlags(ev.flags().0 & EventFlags::MOD_MASK.0),
            timestamp: ev.timestamp(),
        })
    }
}

#[inline]
fn bits(v: f32) -> u32 {
    if v.is_finite() { v.to_bits() } else { 0 }
}

/// A tap / multi tap (`Tap`: `[tap_count, pointer_type | button << 8, 0]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapEvent {
    /// Shared fields.
    pub common: GestureCommon,
    /// Taps recognized so far.
    pub tap_count: u32,
    /// Device of the tapping contact.
    pub pointer_type: PointerType,
    /// W3C button.
    pub button: u8,
}

/// A long press (`LongPress`: `[duration_ms, pointer_type, 0]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongPressEvent {
    /// Shared fields.
    pub common: GestureCommon,
    /// Time since the press began (ms).
    pub duration_ms: u32,
    /// Device of the pressing contact.
    pub pointer_type: PointerType,
}

/// A pan (`Pan`: `[translation_x, translation_y, 0]` + [`NvPanExt`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanEvent {
    /// Shared fields (`x`, `y`: the contacts' centroid).
    pub common: GestureCommon,
    /// Horizontal travel since the pan began (dp).
    pub translation_x: f32,
    /// Vertical travel since the pan began (dp).
    pub translation_y: f32,
    /// Horizontal travel since the previous pan event (dp).
    pub delta_x: f32,
    /// Vertical travel since the previous pan event (dp).
    pub delta_y: f32,
    /// Horizontal velocity (dp/s).
    pub velocity_x: f32,
    /// Vertical velocity (dp/s).
    pub velocity_y: f32,
}

/// A swipe (`Swipe`: `[direction_bits, velocity_x, velocity_y]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeEvent {
    /// Shared fields.
    pub common: GestureCommon,
    /// The recognized direction (one bit; empty before the release).
    pub direction: SwipeDirection,
    /// Release velocity x (dp/s).
    pub velocity_x: f32,
    /// Release velocity y (dp/s).
    pub velocity_y: f32,
}

/// A pinch (`Pinch`: `[scale, scale_delta, velocity]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchEvent {
    /// Shared fields (`x`, `y`: the focal point).
    pub common: GestureCommon,
    /// Scale since the pinch began (`1.0` = unchanged).
    pub scale: f32,
    /// Scale multiplier since the previous event.
    pub scale_delta: f32,
    /// Scale change per second.
    pub velocity: f32,
}

/// A rotation (`Rotate`: `[rotation_rad, rotation_delta_rad, velocity_rad_s]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotateEvent {
    /// Shared fields (`x`, `y`: the focal point).
    pub common: GestureCommon,
    /// Clockwise rotation since the rotation began (radians).
    pub rotation_rad: f32,
    /// Clockwise rotation since the previous event (radians).
    pub rotation_delta_rad: f32,
    /// Angular velocity (radians/s).
    pub velocity_rad_s: f32,
}

/// A manual recognizer's transition or touch sample (`StateChange`:
/// `[from | touch << 8, to, handle]` + the tracked contacts; a touch sample has
/// `phase = Update` and `from == to`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateChangeEvent {
    /// Shared fields (`x`, `y`: the contacts' centroid).
    pub common: GestureCommon,
    /// State before.
    pub from: NvGesturePhase,
    /// State after.
    pub to: NvGesturePhase,
    /// The recognizer's handle.
    pub handle: GestureHandle,
    /// The contact change behind the event (`None` for app commands and arbitration).
    pub touch: NvGestureTouchPhase,
    /// The contacts the recognizer tracks (a lifting contact included).
    pub touches: TouchSnapshot,
}

/// A custom recognizer's event (`Custom`: the recognizer's three payload words).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomEvent {
    /// Shared fields.
    pub common: GestureCommon,
    /// Recognizer-defined words.
    pub payload: CustomGesturePayload,
}

/// Any decoded gesture event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestureEvent {
    /// Tap / multi tap.
    Tap(TapEvent),
    /// Long press.
    LongPress(LongPressEvent),
    /// Pan.
    Pan(PanEvent),
    /// Swipe.
    Swipe(SwipeEvent),
    /// Pinch.
    Pinch(PinchEvent),
    /// Rotation.
    Rotate(RotateEvent),
    /// Manual recognizer.
    StateChange(StateChangeEvent),
    /// Custom recognizer.
    Custom(CustomEvent),
}

impl GestureEvent {
    /// Decodes an `NV_TABLE_GESTURE` event (`None` for any other event).
    pub fn decode(ev: &ValidatedEvent<'_>) -> Option<Self> {
        let w = |i| ev.payload_u32(i);
        let f = |i| ev.payload_f32(i);
        let kind = ev.gesture_event()?;
        let common = GestureCommon::decode(ev, kind)?;
        Some(match kind {
            GestureEventKind::Tap => Self::Tap(TapEvent {
                common,
                tap_count: w(3),
                pointer_type: PointerType::try_from_u8(w(4) as u8)?,
                button: (w(4) >> 8) as u8,
            }),
            GestureEventKind::LongPress => Self::LongPress(LongPressEvent {
                common,
                duration_ms: w(3),
                pointer_type: PointerType::try_from_u8(w(4) as u8)?,
            }),
            GestureEventKind::Pan => {
                let ext = ev.pan_ext().unwrap_or_default();
                Self::Pan(PanEvent {
                    common,
                    translation_x: f(3),
                    translation_y: f(4),
                    delta_x: ext.dx,
                    delta_y: ext.dy,
                    velocity_x: ext.vx,
                    velocity_y: ext.vy,
                })
            }
            GestureEventKind::Swipe => Self::Swipe(SwipeEvent {
                common,
                direction: SwipeDirection::from_bits_truncate(w(3) as u8),
                velocity_x: f(4),
                velocity_y: f(5),
            }),
            GestureEventKind::Pinch => Self::Pinch(PinchEvent {
                common,
                scale: f(3),
                scale_delta: f(4),
                velocity: f(5),
            }),
            GestureEventKind::Rotate => Self::Rotate(RotateEvent {
                common,
                rotation_rad: f(3),
                rotation_delta_rad: f(4),
                velocity_rad_s: f(5),
            }),
            GestureEventKind::StateChange => {
                let mut touches = TouchSnapshot::default();
                for t in ev.gesture_touches() {
                    touches.push(TouchPoint {
                        key: PointerKey::new(
                            PointerType::try_from_u8(t.pointer_type as u8)?,
                            t.pointer_id,
                        ),
                        x: t.x,
                        y: t.y,
                    });
                }
                Self::StateChange(StateChangeEvent {
                    common,
                    from: NvGesturePhase::try_from_u8(w(3) as u8)?,
                    to: NvGesturePhase::try_from_u8(w(4) as u8)?,
                    handle: GestureHandle::from_raw(w(5)),
                    touch: ev.gesture_touch_phase()?,
                    touches,
                })
            }
            GestureEventKind::Custom => Self::Custom(CustomEvent {
                common,
                payload: CustomGesturePayload([w(3), w(4), w(5)]),
            }),
        })
    }

    /// The shared fields.
    pub fn common(&self) -> &GestureCommon {
        match self {
            Self::Tap(e) => &e.common,
            Self::LongPress(e) => &e.common,
            Self::Pan(e) => &e.common,
            Self::Swipe(e) => &e.common,
            Self::Pinch(e) => &e.common,
            Self::Rotate(e) => &e.common,
            Self::StateChange(e) => &e.common,
            Self::Custom(e) => &e.common,
        }
    }

    /// The event's `NvEvent` fields and, for a pan, its [`NvPanExt`] record.
    pub fn encode(&self, t: GestureTarget) -> (GestureEventInput, Option<NvPanExt>) {
        use GestureEventKind as K;
        match self {
            Self::Tap(e) => (
                e.common.input(
                    t,
                    K::Tap,
                    [
                        e.tap_count,
                        e.pointer_type as u32 | (e.button as u32) << 8,
                        0,
                    ],
                ),
                None,
            ),
            Self::LongPress(e) => (
                e.common
                    .input(t, K::LongPress, [e.duration_ms, e.pointer_type as u32, 0]),
                None,
            ),
            Self::Pan(e) => {
                let ext = NvPanExt {
                    dx: e.delta_x,
                    dy: e.delta_y,
                    vx: e.velocity_x,
                    vy: e.velocity_y,
                };
                let ext = if ext.is_valid() {
                    ext
                } else {
                    NvPanExt::default()
                };
                (
                    e.common
                        .input(t, K::Pan, [bits(e.translation_x), bits(e.translation_y), 0]),
                    Some(ext),
                )
            }
            Self::Swipe(e) => (
                e.common.input(
                    t,
                    K::Swipe,
                    [
                        e.direction.bits() as u32,
                        bits(e.velocity_x),
                        bits(e.velocity_y),
                    ],
                ),
                None,
            ),
            Self::Pinch(e) => (
                e.common.input(
                    t,
                    K::Pinch,
                    [bits(e.scale), bits(e.scale_delta), bits(e.velocity)],
                ),
                None,
            ),
            Self::Rotate(e) => (
                e.common.input(
                    t,
                    K::Rotate,
                    [
                        bits(e.rotation_rad),
                        bits(e.rotation_delta_rad),
                        bits(e.velocity_rad_s),
                    ],
                ),
                None,
            ),
            Self::StateChange(e) => (
                e.common.input(
                    t,
                    K::StateChange,
                    [
                        e.from as u32 | (e.touch as u32) << NV_GESTURE_TOUCH_SHIFT,
                        e.to as u32,
                        e.handle.raw(),
                    ],
                ),
                None,
            ),
            Self::Custom(e) => (e.common.input(t, K::Custom, e.payload.0), None),
        }
    }

    /// Appends the event to `out` (zero allocations once `out` is warm).
    pub fn push(
        &self,
        t: GestureTarget,
        out: &mut EventBatchBuf,
    ) -> Result<(), EventValidationError> {
        let (input, pan) = self.encode(t);
        if let Self::StateChange(e) = self {
            let mut touches = [NvGestureTouch::default(); MAX_ACTIVE_POINTERS];
            let n = e.touches.touches().len();
            for (dst, p) in touches.iter_mut().zip(e.touches.touches()) {
                *dst = NvGestureTouch {
                    x: if p.x.is_finite() { p.x } else { 0.0 },
                    y: if p.y.is_finite() { p.y } else { 0.0 },
                    pointer_id: p.key.id,
                    pointer_type: p.key.kind as u32,
                };
            }
            return out.try_push_gesture_touches(input, &touches[..n]);
        }
        out.try_push_gesture(input, pan)
    }
}

/// One contact of a [`TouchSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TouchPoint {
    /// Device kind + host pointer id.
    pub key: PointerKey,
    /// Surface x (dp).
    pub x: f32,
    /// Surface y (dp).
    pub y: f32,
}

/// The contacts a recognizer tracks (fixed capacity, no allocation).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TouchSnapshot {
    len: u8,
    points: [TouchPoint; MAX_ACTIVE_POINTERS],
}

impl TouchSnapshot {
    /// Adds a contact (ignored past [`MAX_ACTIVE_POINTERS`]).
    pub fn push(&mut self, p: TouchPoint) {
        if (self.len as usize) < MAX_ACTIVE_POINTERS {
            self.points[self.len as usize] = p;
            self.len += 1;
        }
    }

    /// The contacts.
    #[inline]
    pub fn touches(&self) -> &[TouchPoint] {
        &self.points[..self.len as usize]
    }

    /// Their centroid (`None` without contacts).
    pub fn centroid(&self) -> Option<[f32; 2]> {
        let t = self.touches();
        let n = t.len() as f32;
        (!t.is_empty()).then(|| {
            [
                t.iter().map(|p| p.x).sum::<f32>() / n,
                t.iter().map(|p| p.y).sum::<f32>() / n,
            ]
        })
    }
}
