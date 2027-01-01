//! `Copy` recognizer configurations and their single-source word encoding inside a
//! [`GestureGraphRes`](crate::GestureGraphRes). A `0` threshold means "the live OS setting"
//! (`NvGestureSettings`: touch / mouse slop, long-press time, double-tap window, fling velocity).

mod filter;

pub use filter::{
    ButtonMask, OffsetRange, PARAM_WORDS, PointerFilter, PointerKinds, SwipeDirection,
};

use nativeview_abi::DurationMs;

use crate::handle::RecognizerKindId;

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

/// Travel that decides on an axis: what scrollers and navigators wait for too. With more, whatever lies around the node
/// would start first and the swipe would move both.
const AXIS_SLOP: f32 = nativeview_abi::runtime::TOUCH_SLOP_DP as f32;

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

    /// Activates after the slop of a touch horizontally, fails after as much vertically (rows inside a vertical
    /// list).
    pub const fn horizontal() -> Self {
        Self::new()
            .active_offset_x(OffsetRange::symmetric(AXIS_SLOP))
            .fail_offset_y(OffsetRange::symmetric(AXIS_SLOP))
    }

    /// Activates after the slop of a touch vertically, fails after as much horizontally.
    pub const fn vertical() -> Self {
        Self::new()
            .active_offset_y(OffsetRange::symmetric(AXIS_SLOP))
            .fail_offset_x(OffsetRange::symmetric(AXIS_SLOP))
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
        Self { min_span_dp: 8.0, scale_slop: 0.04, allow_trackpad: true }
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
        Self { min_span_dp: 8.0, rotation_slop_rad: 0.08, allow_trackpad: true }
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
