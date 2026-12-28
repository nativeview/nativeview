//! [`Recognizer`]: one graph leaf (a recognizer kind and its configuration) and its
//! single-source word encoding inside a [`GestureGraphRes`](crate::GestureGraphRes).

use nativeview_abi::DurationMs;

use crate::config::{
    CustomConfig, LongPressConfig, ManualConfig, OffsetRange, PARAM_WORDS, PanConfig, PinchConfig,
    PointerFilter, RotateConfig, SwipeConfig, SwipeDirection, TapConfig,
};
use crate::handle::RecognizerKindId;

/// One recognizer leaf of a gesture graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Recognizer {
    /// Tap / multi tap.
    Tap(TapConfig),
    /// Long press.
    LongPress(LongPressConfig),
    /// Pan.
    Pan(PanConfig),
    /// Swipe / fling.
    Swipe(SwipeConfig),
    /// Pinch.
    Pinch(PinchConfig),
    /// Rotation.
    Rotate(RotateConfig),
    /// App-driven recognizer.
    Manual(ManualConfig),
    /// Registered custom recognizer.
    Custom(CustomConfig),
}

/// Leaf kind tags in the graph words.
pub(crate) mod tag {
    pub const TAP: u8 = 1;
    pub const LONG_PRESS: u8 = 2;
    pub const PAN: u8 = 3;
    pub const SWIPE: u8 = 4;
    pub const PINCH: u8 = 5;
    pub const ROTATE: u8 = 6;
    pub const MANUAL: u8 = 7;
    pub const CUSTOM: u8 = 8;
}

const PAN_MANUAL: u32 = 1 << 0;
const PAN_LONG_PRESS: u32 = 1 << 1;
const PAN_RANGE_BIT: u32 = 2;

#[inline]
fn f(w: u32) -> f32 {
    f32::from_bits(w)
}

#[inline]
fn nonneg(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

impl Recognizer {
    /// The pointer filter (`PointerFilter::DEFAULT` for pinch / rotate).
    pub const fn pointers(&self) -> PointerFilter {
        match self {
            Self::Tap(c) => c.pointers,
            Self::LongPress(c) => c.pointers,
            Self::Pan(c) => c.pointers,
            Self::Swipe(c) => c.pointers,
            Self::Manual(c) => c.pointers,
            Self::Custom(c) => c.pointers,
            Self::Pinch(_) | Self::Rotate(_) => PointerFilter::DEFAULT,
        }
    }

    /// `(tag, pointer filter word, params)`.
    pub(crate) fn encode(&self) -> (u8, u32, [u32; PARAM_WORDS]) {
        let mut p = [0u32; PARAM_WORDS];
        let tag = match *self {
            Self::Tap(c) => {
                p[..5].copy_from_slice(&[
                    c.count as u32,
                    c.max_duration_ms.raw(),
                    c.max_delay_ms.raw(),
                    c.max_distance_dp.to_bits(),
                    c.max_spacing_dp.to_bits(),
                ]);
                tag::TAP
            }
            Self::LongPress(c) => {
                p[..2].copy_from_slice(&[c.min_duration_ms.raw(), c.max_distance_dp.to_bits()]);
                tag::LONG_PRESS
            }
            Self::Pan(c) => {
                let mut flags = if c.manual_activation { PAN_MANUAL } else { 0 };
                if c.activate_after_long_press_ms.is_some() {
                    flags |= PAN_LONG_PRESS;
                }
                let ranges = [
                    c.active_offset_x,
                    c.active_offset_y,
                    c.fail_offset_x,
                    c.fail_offset_y,
                ];
                for (i, r) in ranges.into_iter().enumerate() {
                    if let Some(r) = r {
                        flags |= 1 << (PAN_RANGE_BIT + i as u32);
                        p[3 + 2 * i] = r.min.to_bits();
                        p[4 + 2 * i] = r.max.to_bits();
                    }
                }
                p[0] = flags;
                p[1] = c.min_distance_dp.to_bits();
                p[2] = c.activate_after_long_press_ms.map_or(0, DurationMs::raw);
                tag::PAN
            }
            Self::Swipe(c) => {
                p[..4].copy_from_slice(&[
                    c.directions.bits() as u32,
                    c.min_velocity_dp_s.to_bits(),
                    c.min_distance_dp.to_bits(),
                    c.max_duration_ms.raw(),
                ]);
                tag::SWIPE
            }
            Self::Pinch(c) => {
                p[..3].copy_from_slice(&[
                    c.allow_trackpad as u32,
                    c.min_span_dp.to_bits(),
                    c.scale_slop.to_bits(),
                ]);
                tag::PINCH
            }
            Self::Rotate(c) => {
                p[..3].copy_from_slice(&[
                    c.allow_trackpad as u32,
                    c.min_span_dp.to_bits(),
                    c.rotation_slop_rad.to_bits(),
                ]);
                tag::ROTATE
            }
            Self::Manual(_) => tag::MANUAL,
            Self::Custom(c) => {
                p[0] = c.kind_id.0;
                p[1..5].copy_from_slice(&c.params);
                tag::CUSTOM
            }
        };
        (tag, self.pointers().word(), p)
    }

    /// Decodes a leaf (`None` for an unknown tag).
    pub(crate) fn decode(tag: u8, filter: u32, p: &[u32; PARAM_WORDS]) -> Option<Self> {
        let pointers = PointerFilter::from_word(filter);
        Some(match tag {
            tag::TAP => Self::Tap(TapConfig {
                count: p[0] as u8,
                max_duration_ms: DurationMs(p[1]),
                max_delay_ms: DurationMs(p[2]),
                max_distance_dp: f(p[3]),
                max_spacing_dp: f(p[4]),
                pointers,
            }),
            tag::LONG_PRESS => Self::LongPress(LongPressConfig {
                min_duration_ms: DurationMs(p[0]),
                max_distance_dp: f(p[1]),
                pointers,
            }),
            tag::PAN => {
                let range = |i: usize| {
                    (p[0] & (1 << (PAN_RANGE_BIT + i as u32)) != 0)
                        .then(|| OffsetRange::new(f(p[3 + 2 * i]), f(p[4 + 2 * i])))
                };
                Self::Pan(PanConfig {
                    min_distance_dp: f(p[1]),
                    active_offset_x: range(0),
                    active_offset_y: range(1),
                    fail_offset_x: range(2),
                    fail_offset_y: range(3),
                    activate_after_long_press_ms: (p[0] & PAN_LONG_PRESS != 0)
                        .then_some(DurationMs(p[2])),
                    manual_activation: p[0] & PAN_MANUAL != 0,
                    pointers,
                })
            }
            tag::SWIPE => Self::Swipe(SwipeConfig {
                directions: SwipeDirection::from_bits_truncate(p[0] as u8),
                min_velocity_dp_s: f(p[1]),
                min_distance_dp: f(p[2]),
                max_duration_ms: DurationMs(p[3]),
                pointers,
            }),
            tag::PINCH => Self::Pinch(PinchConfig {
                allow_trackpad: p[0] != 0,
                min_span_dp: f(p[1]),
                scale_slop: f(p[2]),
            }),
            tag::ROTATE => Self::Rotate(RotateConfig {
                allow_trackpad: p[0] != 0,
                min_span_dp: f(p[1]),
                rotation_slop_rad: f(p[2]),
            }),
            tag::MANUAL => Self::Manual(ManualConfig { pointers }),
            tag::CUSTOM => Self::Custom(CustomConfig {
                kind_id: RecognizerKindId(p[0]),
                params: [p[1], p[2], p[3], p[4]],
                pointers,
            }),
            _ => return None,
        })
    }

    /// Every threshold is in range and every field round-trips through [`Self::encode`].
    pub(crate) fn is_valid(&self) -> bool {
        let ranges_ok = |c: &PanConfig| {
            [
                c.active_offset_x,
                c.active_offset_y,
                c.fail_offset_x,
                c.fail_offset_y,
            ]
            .into_iter()
            .flatten()
            .all(OffsetRange::is_valid)
        };
        self.pointers().is_valid()
            && match self {
                Self::Tap(c) => {
                    c.count >= 1 && nonneg(c.max_distance_dp) && nonneg(c.max_spacing_dp)
                }
                Self::LongPress(c) => nonneg(c.max_distance_dp),
                Self::Pan(c) => {
                    nonneg(c.min_distance_dp)
                        && ranges_ok(c)
                        && c.activate_after_long_press_ms != Some(DurationMs::ZERO)
                }
                Self::Swipe(c) => {
                    !c.directions.is_empty()
                        && nonneg(c.min_velocity_dp_s)
                        && nonneg(c.min_distance_dp)
                }
                Self::Pinch(c) => nonneg(c.min_span_dp) && nonneg(c.scale_slop),
                Self::Rotate(c) => nonneg(c.min_span_dp) && nonneg(c.rotation_slop_rad),
                Self::Manual(_) => true,
                Self::Custom(c) => c.kind_id.0 != 0,
            }
    }
}
