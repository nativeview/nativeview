//! `Copy` recognizer configurations and their single-source word encoding inside a
//! [`GestureGraphRes`](crate::GestureGraphRes). A `0` threshold means "the live OS setting"
//! (`NvGestureSettings`: touch / mouse slop, long-press time, double-tap window, fling velocity).

use nativeview_abi::{DurationMs, define_bitflags};
use nativeview_engine::tracker::PointerType;

use crate::handle::RecognizerKindId;

/// Words of recognizer-specific parameters in one graph leaf.
pub const PARAM_WORDS: usize = 12;

define_bitflags! {
    /// Pointer device kinds a recognizer accepts (bit `n` = `PointerType` `n`).
    pub struct PointerKinds(u8) {
        /// Mouse (and trackpad clicks).
        const MOUSE = 1 << 0;
        /// Pen / stylus.
        const PEN = 1 << 1;
        /// Touch contacts.
        const TOUCH = 1 << 2;
    }
}

impl PointerKinds {
    /// Whether `kind` is accepted.
    #[inline]
    pub const fn accepts(self, kind: PointerType) -> bool {
        self.0 & (1 << kind as u8) != 0
    }
}

define_bitflags! {
    /// Mouse / pen buttons a recognizer accepts (bit `n` = W3C `button` `n`). Touch contacts are
    /// always button `0`.
    pub struct ButtonMask(u8) {
        /// Primary (left) button.
        const PRIMARY = 1 << 0;
        /// Auxiliary (middle) button.
        const AUXILIARY = 1 << 1;
        /// Secondary (right) button.
        const SECONDARY = 1 << 2;
    }
}

impl ButtonMask {
    /// Whether W3C `button` is accepted.
    #[inline]
    pub const fn accepts(self, button: u8) -> bool {
        button < 8 && self.0 & (1 << button) != 0
    }
}

define_bitflags! {
    /// Swipe directions (also the `direction_bits` of a swipe event).
    pub struct SwipeDirection(u8) {
        /// Towards negative x.
        const LEFT = 1 << 0;
        /// Towards positive x.
        const RIGHT = 1 << 1;
        /// Towards negative y.
        const UP = 1 << 2;
        /// Towards positive y.
        const DOWN = 1 << 3;
    }
}

impl SwipeDirection {
    /// `LEFT | RIGHT`.
    pub const HORIZONTAL: Self = Self::LEFT.union(Self::RIGHT);
    /// `UP | DOWN`.
    pub const VERTICAL: Self = Self::UP.union(Self::DOWN);
}

/// Which contacts a recognizer accepts and how many it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerFilter {
    /// Accepted device kinds (default: all).
    pub kinds: PointerKinds,
    /// Accepted mouse / pen buttons (default: primary).
    pub buttons: ButtonMask,
    /// Contacts needed to activate (default `1`).
    pub min_pointers: u8,
    /// Contacts allowed (default `10`); more fails a recognizer that has not activated.
    pub max_pointers: u8,
}

impl PointerFilter {
    /// Every device, primary button, 1..=10 contacts.
    pub const DEFAULT: Self = Self {
        kinds: PointerKinds::ALL,
        buttons: ButtonMask::PRIMARY,
        min_pointers: 1,
        max_pointers: 10,
    };

    pub(crate) const fn word(self) -> u32 {
        self.kinds.bits() as u32
            | (self.buttons.bits() as u32) << 8
            | (self.min_pointers as u32) << 16
            | (self.max_pointers as u32) << 24
    }

    pub(crate) const fn from_word(w: u32) -> Self {
        Self {
            kinds: PointerKinds::from_bits_truncate(w as u8),
            buttons: ButtonMask::from_bits_truncate((w >> 8) as u8),
            min_pointers: (w >> 16) as u8,
            max_pointers: (w >> 24) as u8,
        }
    }

    /// Whether a contact of `kind` pressed with W3C `button` qualifies (touch is always button
    /// `0`).
    #[inline]
    pub const fn accepts(self, kind: PointerType, button: u8) -> bool {
        self.kinds.accepts(kind)
            && (matches!(kind, PointerType::Touch) || self.buttons.accepts(button))
    }

    pub(crate) const fn is_valid(self) -> bool {
        !self.kinds.is_empty()
            && self.min_pointers >= 1
            && self.min_pointers <= self.max_pointers
            && self.max_pointers <= 10
    }
}

impl Default for PointerFilter {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A translation range (dp) relative to where the gesture began; React Native Gesture Handler's
/// `activeOffsetX` / `failOffsetX` semantics. `min <= 0 <= max`; either end may be infinite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffsetRange {
    /// Lower bound (`<= 0`).
    pub min: f32,
    /// Upper bound (`>= 0`).
    pub max: f32,
}

impl OffsetRange {
    /// `[min, max]` (`min <= 0 <= max`).
    #[inline]
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// `[-d, d]` for a non-negative `d`.
    #[inline]
    pub const fn symmetric(d: f32) -> Self {
        Self { min: -d, max: d }
    }

    /// `value` leaves the range.
    #[inline]
    pub fn exceeded_by(self, value: f32) -> bool {
        value < self.min || value > self.max
    }

    pub(crate) fn is_valid(self) -> bool {
        !self.min.is_nan() && !self.max.is_nan() && self.min <= 0.0 && self.max >= 0.0
    }
}

impl From<core::ops::RangeInclusive<f32>> for OffsetRange {
    fn from(r: core::ops::RangeInclusive<f32>) -> Self {
        Self::new(*r.start(), *r.end())
    }
}

impl From<f32> for OffsetRange {
    /// RNGH's single-number form: `(-inf, p]` for `p >= 0`, `[p, inf)` for `p < 0`.
    fn from(p: f32) -> Self {
        if p >= 0.0 {
            Self::new(f32::NEG_INFINITY, p)
        } else {
            Self::new(p, f32::INFINITY)
        }
    }
}

macro_rules! pointer_filter_builders {
    ($($ty:ty),*) => {$(
        impl $ty {
            /// Accepted device kinds.
            #[must_use]
            pub const fn pointer_kinds(mut self, kinds: PointerKinds) -> Self {
                self.pointers.kinds = kinds;
                self
            }

            /// Accepted mouse / pen buttons.
            #[must_use]
            pub const fn buttons(mut self, buttons: ButtonMask) -> Self {
                self.pointers.buttons = buttons;
                self
            }

            /// Contacts needed to activate.
            #[must_use]
            pub const fn min_pointers(mut self, n: u8) -> Self {
                self.pointers.min_pointers = n;
                self
            }

            /// Contacts allowed.
            #[must_use]
            pub const fn max_pointers(mut self, n: u8) -> Self {
                self.pointers.max_pointers = n;
                self
            }
        }
    )*};
}

/// A tap (`count = 1`), double tap (`2`) or multi tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapConfig {
    /// Taps in the sequence.
    pub count: u8,
    /// Longest press of one tap (ms, `0` = 500).
    pub max_duration_ms: DurationMs,
    /// Longest gap between taps (ms, `0` = OS double-tap time).
    pub max_delay_ms: DurationMs,
    /// Travel (dp) before the contact stops being a tap (`0` = OS slop for the device).
    pub max_distance_dp: f32,
    /// Farthest a later tap may land from the first (dp, `0` = [`TapConfig::DEFAULT_SPACING_DP`]).
    pub max_spacing_dp: f32,
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

impl TapConfig {
    /// Default longest tap press (ms).
    pub const DEFAULT_MAX_DURATION_MS: u32 = 500;
    /// Default farthest distance between the taps of a multi tap (dp).
    pub const DEFAULT_SPACING_DP: f32 = 40.0;

    /// A single tap.
    pub const fn new() -> Self {
        Self {
            count: 1,
            max_duration_ms: DurationMs::ZERO,
            max_delay_ms: DurationMs::ZERO,
            max_distance_dp: 0.0,
            max_spacing_dp: 0.0,
            pointers: PointerFilter::DEFAULT,
        }
    }

    /// Taps in the sequence (`2` = double tap).
    #[must_use]
    pub const fn count(mut self, count: u8) -> Self {
        self.count = count;
        self
    }

    /// Longest press of one tap.
    #[must_use]
    pub const fn max_duration_ms(mut self, ms: u32) -> Self {
        self.max_duration_ms = DurationMs(ms);
        self
    }

    /// Longest gap between taps.
    #[must_use]
    pub const fn max_delay_ms(mut self, ms: u32) -> Self {
        self.max_delay_ms = DurationMs(ms);
        self
    }

    /// Travel before the contact stops being a tap.
    #[must_use]
    pub const fn max_distance_dp(mut self, dp: f32) -> Self {
        self.max_distance_dp = dp;
        self
    }
}

/// A press held in place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongPressConfig {
    /// Hold time (ms, `0` = OS long-press time).
    pub min_duration_ms: DurationMs,
    /// Travel (dp) that fails the press (`0` = OS slop for the device).
    pub max_distance_dp: f32,
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

impl LongPressConfig {
    /// OS defaults.
    pub const fn new() -> Self {
        Self {
            min_duration_ms: DurationMs::ZERO,
            max_distance_dp: 0.0,
            pointers: PointerFilter::DEFAULT,
        }
    }

    /// Hold time.
    #[must_use]
    pub const fn min_duration_ms(mut self, ms: u32) -> Self {
        self.min_duration_ms = DurationMs(ms);
        self
    }

    /// Travel that fails the press.
    #[must_use]
    pub const fn max_distance_dp(mut self, dp: f32) -> Self {
        self.max_distance_dp = dp;
        self
    }
}

/// A drag of one or more contacts (their centroid).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanConfig {
    /// Travel (dp) that activates the pan (`0` = OS slop when no active offset is set; with an
    /// active offset only an explicit distance also activates).
    pub min_distance_dp: f32,
    /// Horizontal translation range that does not activate; leaving it activates.
    pub active_offset_x: Option<OffsetRange>,
    /// Vertical translation range that does not activate; leaving it activates.
    pub active_offset_y: Option<OffsetRange>,
    /// Horizontal translation range the pan may move in before activating; leaving it fails.
    pub fail_offset_x: Option<OffsetRange>,
    /// Vertical translation range the pan may move in before activating; leaving it fails.
    pub fail_offset_y: Option<OffsetRange>,
    /// Activate after holding this long (ms) instead of on travel; moving earlier fails.
    pub activate_after_long_press_ms: Option<DurationMs>,
    /// Never activate by itself: wait for a `GestureCommand` (`GestureStateManager`).
    pub manual_activation: bool,
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

impl PanConfig {
    /// A free pan (both axes) activating at the OS slop.
    pub const fn new() -> Self {
        Self {
            min_distance_dp: 0.0,
            active_offset_x: None,
            active_offset_y: None,
            fail_offset_x: None,
            fail_offset_y: None,
            activate_after_long_press_ms: None,
            manual_activation: false,
            pointers: PointerFilter::DEFAULT,
        }
    }

    /// [`Self::new`].
    pub const fn free() -> Self {
        Self::new()
    }

    /// Activates after 10 dp horizontally, fails after 10 dp vertically (rows inside a vertical
    /// list).
    pub const fn horizontal() -> Self {
        Self::new()
            .active_offset_x(OffsetRange::symmetric(10.0))
            .fail_offset_y(OffsetRange::symmetric(10.0))
    }

    /// Activates after 10 dp vertically, fails after 10 dp horizontally.
    pub const fn vertical() -> Self {
        Self::new()
            .active_offset_y(OffsetRange::symmetric(10.0))
            .fail_offset_x(OffsetRange::symmetric(10.0))
    }

    /// Travel that activates.
    #[must_use]
    pub const fn min_distance_dp(mut self, dp: f32) -> Self {
        self.min_distance_dp = dp;
        self
    }

    /// Horizontal range that does not activate.
    #[must_use]
    pub const fn active_offset_x(mut self, r: OffsetRange) -> Self {
        self.active_offset_x = Some(r);
        self
    }

    /// Vertical range that does not activate.
    #[must_use]
    pub const fn active_offset_y(mut self, r: OffsetRange) -> Self {
        self.active_offset_y = Some(r);
        self
    }

    /// Horizontal range outside which the pan fails before activating.
    #[must_use]
    pub const fn fail_offset_x(mut self, r: OffsetRange) -> Self {
        self.fail_offset_x = Some(r);
        self
    }

    /// Vertical range outside which the pan fails before activating.
    #[must_use]
    pub const fn fail_offset_y(mut self, r: OffsetRange) -> Self {
        self.fail_offset_y = Some(r);
        self
    }

    /// Activate after holding `ms` instead of on travel.
    #[must_use]
    pub const fn activate_after_long_press_ms(mut self, ms: u32) -> Self {
        self.activate_after_long_press_ms = Some(DurationMs(ms));
        self
    }

    /// Wait for an explicit `GestureCommand::Activate`.
    #[must_use]
    pub const fn manual_activation(mut self, manual: bool) -> Self {
        self.manual_activation = manual;
        self
    }

    /// Whether the pan can activate horizontally / vertically (`(x, y)`): along an axis with an
    /// active offset, or by travel (`min_distance_dp`, or no active offset at all) along an axis
    /// without a fail offset.
    pub const fn axes(&self) -> (bool, bool) {
        let by_travel = self.min_distance_dp > 0.0
            || (self.active_offset_x.is_none() && self.active_offset_y.is_none());
        (
            self.active_offset_x.is_some() || (by_travel && self.fail_offset_x.is_none()),
            self.active_offset_y.is_some() || (by_travel && self.fail_offset_y.is_none()),
        )
    }
}

/// A quick flick in one of the allowed directions, recognized on release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeConfig {
    /// Allowed directions.
    pub directions: SwipeDirection,
    /// Release velocity (dp/s) along the direction (`0` = [`SwipeConfig::DEFAULT_MIN_VELOCITY_DP_S`]
    /// or the OS fling velocity, whichever is higher).
    pub min_velocity_dp_s: f32,
    /// Travel (dp) along the direction (`0` = OS slop).
    pub min_distance_dp: f32,
    /// Longest swipe (ms, `0` = unlimited).
    pub max_duration_ms: DurationMs,
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

impl SwipeConfig {
    /// Default minimum swipe velocity (dp/s).
    pub const DEFAULT_MIN_VELOCITY_DP_S: f32 = 300.0;

    /// A swipe in `directions`.
    pub const fn new(directions: SwipeDirection) -> Self {
        Self {
            directions,
            min_velocity_dp_s: 0.0,
            min_distance_dp: 0.0,
            max_duration_ms: DurationMs::ZERO,
            pointers: PointerFilter::DEFAULT,
        }
    }

    /// Release velocity needed.
    #[must_use]
    pub const fn min_velocity_dp_s(mut self, v: f32) -> Self {
        self.min_velocity_dp_s = v;
        self
    }

    /// Travel needed.
    #[must_use]
    pub const fn min_distance_dp(mut self, dp: f32) -> Self {
        self.min_distance_dp = dp;
        self
    }

    /// Longest swipe.
    #[must_use]
    pub const fn max_duration_ms(mut self, ms: u32) -> Self {
        self.max_duration_ms = DurationMs(ms);
        self
    }
}

/// Two or more contacts spreading / closing, or a trackpad pinch (`Magnify`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchConfig {
    /// Contact spread (dp) below which scale is not measured.
    pub min_span_dp: f32,
    /// Relative scale change that activates (`0.04` = 4 %).
    pub scale_slop: f32,
    /// Trackpad `Magnify` samples drive the pinch too.
    pub allow_trackpad: bool,
}

impl PinchConfig {
    /// 8 dp span, 4 % slop, trackpad allowed.
    pub const fn new() -> Self {
        Self {
            min_span_dp: 8.0,
            scale_slop: 0.04,
            allow_trackpad: true,
        }
    }
}

/// Two or more contacts turning, or a trackpad rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotateConfig {
    /// Contact spread (dp) below which the angle is not measured.
    pub min_span_dp: f32,
    /// Rotation (radians) that activates.
    pub rotation_slop_rad: f32,
    /// Trackpad `Rotate` samples drive the rotation too.
    pub allow_trackpad: bool,
}

impl RotateConfig {
    /// 8 dp span, 0.08 rad slop, trackpad allowed.
    pub const fn new() -> Self {
        Self {
            min_span_dp: 8.0,
            rotation_slop_rad: 0.08,
            allow_trackpad: true,
        }
    }
}

/// A recognizer the app drives itself through `GestureCommand`s: it begins on the first
/// accepted contact and reports every touch sample.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ManualConfig {
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

/// A registered custom recognizer kind and its four parameter words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomConfig {
    /// The registered kind.
    pub kind_id: RecognizerKindId,
    /// Kind-specific parameters (see the recognizer's docs).
    pub params: [u32; 4],
    /// Accepted contacts.
    pub pointers: PointerFilter,
}

pointer_filter_builders!(
    TapConfig,
    LongPressConfig,
    PanConfig,
    SwipeConfig,
    ManualConfig,
    CustomConfig
);

macro_rules! const_default {
    ($($ty:ty),*) => {$(
        impl Default for $ty {
            fn default() -> Self {
                Self::new()
            }
        }
    )*};
}
const_default!(
    TapConfig,
    LongPressConfig,
    PanConfig,
    PinchConfig,
    RotateConfig
);
