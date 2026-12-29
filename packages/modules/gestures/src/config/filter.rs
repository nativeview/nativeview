//! Pointer filters, bitflags, and offset ranges shared across gesture recognizer configs.

use nativeview_abi::define_bitflags;
use nativeview_engine::tracker::PointerType;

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
