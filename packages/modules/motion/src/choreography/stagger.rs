//! [`stagger`]: per-item delays for list entrances and cascades.

use nativeview_abi::DurationMs;

/// Which item of a staggered group starts first; delays grow with the distance from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StaggerFrom {
    /// The first item starts first.
    #[default]
    First,
    /// The last item starts first.
    Last,
    /// The middle starts first (for an even count, the two middle items share the smallest
    /// delay, half a step).
    Center,
    /// Item `i` (clamped to the group) starts first.
    Index(usize),
}

/// The delay of item `index` of `count` items staggered by `delay_ms` from `from`, in ms.
///
/// The result saturates at `u32::MAX`; `count == 0` yields `0`, and an `index` past the group
/// counts as its last item.
///
/// ```rust
/// use nativeview_motion::{stagger, StaggerFrom};
///
/// let delays: Vec<u32> = (0..5).map(|i| stagger(40, i, 5, StaggerFrom::Center)).collect();
/// assert_eq!(delays, [80, 40, 0, 40, 80]);
/// assert_eq!(stagger(40, 0, 4, StaggerFrom::Center), 60); // 1.5 steps from the middle
/// ```
pub fn stagger(delay_ms: u32, index: usize, count: usize, from: StaggerFrom) -> u32 {
    let Some(last) = count.checked_sub(1) else {
        return 0;
    };
    let index = index.min(last) as f64;
    let origin = match from {
        StaggerFrom::First => 0.0,
        StaggerFrom::Last => last as f64,
        StaggerFrom::Center => last as f64 / 2.0,
        StaggerFrom::Index(i) => i.min(last) as f64,
    };
    // `as` saturates float-to-int casts.
    ((index - origin).abs() * f64::from(delay_ms)).round() as u32
}

/// A stagger with a leading delay: item delays are `start_delay_ms + stagger(delay_ms, ..)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct StaggerSpec {
    /// Step between neighbouring items (ms).
    pub delay_ms: DurationMs,
    /// Delay before the first item starts (ms).
    pub start_delay_ms: DurationMs,
    /// Which item starts first.
    pub from: StaggerFrom,
}

impl StaggerSpec {
    /// Steps of `delay_ms` from the first item, without a leading delay.
    #[inline]
    pub const fn new(delay_ms: u32) -> Self {
        Self {
            delay_ms: DurationMs(delay_ms),
            start_delay_ms: DurationMs::ZERO,
            from: StaggerFrom::First,
        }
    }

    /// Delay before the first item starts.
    #[must_use]
    #[inline]
    pub const fn start_delay_ms(mut self, ms: u32) -> Self {
        self.start_delay_ms = DurationMs(ms);
        self
    }

    /// Which item starts first.
    #[must_use]
    #[inline]
    pub const fn from(mut self, from: StaggerFrom) -> Self {
        self.from = from;
        self
    }

    /// The delay of item `index` of `count` (saturating).
    #[inline]
    pub fn delay_for(&self, index: usize, count: usize) -> u32 {
        self.start_delay_ms
            .raw()
            .saturating_add(stagger(self.delay_ms.raw(), index, count, self.from))
    }
}
