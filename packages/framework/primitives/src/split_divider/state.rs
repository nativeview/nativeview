//! How a divider behaves, without nodes or events: sizes go in, and the place where the divider then is comes out.

use crate::focus::Orientation;

/// A quarter, the half and three quarters.
pub const DEFAULT_SPLIT_DETENTS: [f32; 3] = [0.25, 0.5, 0.75];

/// How near to a detent a divider has to be let go to snap to it, in logical pixels.
pub const DEFAULT_SNAP_TOLERANCE_PX: f32 = 8.0;

/// The detents of the app, ascending and within `0.0..=1.0`, or [`DEFAULT_SPLIT_DETENTS`].
#[must_use]
pub fn split_detents(of_app: Option<Vec<f32>>) -> Vec<f32> {
    let mut detents = of_app.unwrap_or_else(|| DEFAULT_SPLIT_DETENTS.to_vec());
    detents.retain(|detent| (0.0..=1.0).contains(detent));
    detents.sort_by(f32::total_cmp);
    detents.dedup();
    detents
}

/// How far the arrow keys move a divider, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeSteps {
    /// For an arrow key.
    pub arrow_px: f32,
    /// For an arrow key with Shift.
    pub shift_px: f32,
}

impl Default for ResizeSteps {
    fn default() -> Self {
        Self { arrow_px: 16.0, shift_px: 64.0 }
    }
}

impl ResizeSteps {
    /// The step with or without Shift. One that is no distance counts as the default.
    #[must_use]
    pub fn px(self, shift: bool) -> f32 {
        let of = |steps: Self| if shift { steps.shift_px } else { steps.arrow_px };
        Some(of(self)).filter(|px| px.is_finite() && *px > 0.0).unwrap_or_else(|| of(Self::default()))
    }
}

/// One of the two sides of a divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitSide {
    /// The leading or upper side.
    First,
    /// The trailing or lower side.
    Second,
}

impl SplitSide {
    /// Both, the first one first.
    pub const BOTH: [Self; 2] = [Self::First, Self::Second];
}

/// What a key does to a divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitKey {
    /// Moves it by a step.
    Step {
        /// Whether the first side grows.
        forward: bool,
    },
    /// Moves it as far as it goes.
    Limit {
        /// Whether the first side grows.
        forward: bool,
    },
    /// Folds a side, or opens what is folded.
    Fold,
    /// Brings the first ratio back.
    Reset,
}

impl SplitKey {
    /// What `key` does between two sides along `axis`. `None` for other keys.
    #[must_use]
    pub fn of(key: &str, axis: Orientation, is_rtl: bool) -> Option<Self> {
        Some(match (axis, key) {
            (Orientation::Horizontal, "ArrowRight") => Self::Step { forward: !is_rtl },
            (Orientation::Horizontal, "ArrowLeft") => Self::Step { forward: is_rtl },
            (Orientation::Vertical, "ArrowDown") => Self::Step { forward: true },
            (Orientation::Vertical, "ArrowUp") => Self::Step { forward: false },
            (_, "Home") => Self::Limit { forward: false },
            (_, "End") => Self::Limit { forward: true },
            (_, "Enter" | " " | "Space") => Self::Fold,
            (_, "Delete" | "Backspace") => Self::Reset,
            _ => return None,
        })
    }
}

/// Where a divider is: the ratio that the first side has, or has again once nothing is folded, and what is folded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitPlace {
    /// Part of the space that the first side has.
    pub ratio: f32,
    /// Which sides are folded, in the order of [`SplitSide::BOTH`].
    pub folded: [bool; 2],
}

/// A divider and its two sides as they are now. Pairs are in the order of [`SplitSide::BOTH`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitMetrics {
    /// Where the divider is.
    pub place: SplitPlace,
    /// The ratio that a reset brings back.
    pub default_ratio: f32,
    /// Least ratio while both sides are open.
    pub min_ratio: f32,
    /// Greatest ratio while both sides are open.
    pub max_ratio: f32,
    /// Space of both sides together, in logical pixels.
    pub usable_px: f32,
    /// Extent of each side.
    pub side_px: [f32; 2],
    /// Which sides the keyboard can fold.
    pub foldable: [bool; 2],
    /// Extent below which a drag folds the side, or above which it opens it if it is folded. 0 when a drag never folds it.
    pub fold_below_px: [f32; 2],
}

impl SplitMetrics {
    /// Whether [`SplitKey::Fold`] does something.
    #[must_use]
    pub fn can_fold(&self) -> bool {
        self.foldable.contains(&true) || self.place.folded.contains(&true)
    }

    /// The place with both sides open and as near to `ratio` as the limits allow.
    fn open_at(&self, ratio: f32) -> SplitPlace {
        let ratio = if self.usable_px > 0.0 { ratio.max(self.min_ratio).min(self.max_ratio) } else { ratio };
        SplitPlace { ratio, folded: [false; 2] }
    }

    /// The place after `key`, where a step is `step_px` long.
    ///
    /// A key that makes a folded side larger opens it: a step with the size it had. One that would make it smaller does
    /// nothing. [`SplitKey::Fold`] folds the smaller side.
    #[must_use]
    pub fn after_key(&self, key: SplitKey, step_px: f32) -> SplitPlace {
        let mut place = self.place;
        let forward = match key {
            SplitKey::Step { forward } | SplitKey::Limit { forward } => forward,
            SplitKey::Reset => return self.open_at(self.default_ratio),
            SplitKey::Fold => {
                if place.folded.contains(&true) {
                    place.folded = [false; 2];
                } else if self.foldable == [true; 2] {
                    place.folded[usize::from(self.side_px[1] < self.side_px[0])] = true;
                } else {
                    place.folded = self.foldable;
                }
                return place;
            }
        };
        let (grows, shrinks) = if forward { (0, 1) } else { (1, 0) };
        let was_folded = std::mem::replace(&mut place.folded[grows], false);
        if place.folded[shrinks] || self.usable_px <= 0.0 {
            return place;
        }
        match key {
            SplitKey::Limit { .. } => self.open_at(if forward { self.max_ratio } else { self.min_ratio }),
            _ if was_folded => place,
            _ => {
                let by = if forward { step_px } else { -step_px };
                self.open_at((self.side_px[0] + by) / self.usable_px)
            }
        }
    }

    /// The place in a drag that began at `held` and has made the first side `by_px` larger.
    ///
    /// A side folds when the drag has made it smaller, also if the threshold is above its size from before the drag. A
    /// side that the drag folds has its size from before the drag when it opens again. Only one side folds: the other
    /// one gets its space.
    #[must_use]
    pub fn dragged(&self, held: &Self, by_px: f32) -> SplitPlace {
        if self.usable_px <= 0.0 {
            return self.place;
        }
        // The space may have got another size in the meantime.
        let scale = if held.usable_px > 0.0 { self.usable_px / held.usable_px } else { 1.0 };
        let before = held.side_px.map(|px| px * scale);
        let wanted = [before[0] + by_px, before[1] - by_px];
        let mut folded = [false; 2];
        for side in 0..2 {
            let (was, edge) = (self.place.folded[side], self.fold_below_px[side]);
            let may_fold = held.place.folded[side] || wanted[side] < before[side];
            let is_below = (edge > 0.0 && may_fold && wanted[side] < edge) || (was && wanted[side] <= 0.0);
            folded[side] = is_below && (was || !folded[0]);
        }
        if folded.contains(&true) {
            return SplitPlace { ratio: held.place.ratio, folded };
        }
        self.open_at(wanted[0] / self.usable_px)
    }

    /// The place when the divider is let go: at the nearest of `detents` within `tolerance_px`, or where it is.
    #[must_use]
    pub fn snapped(&self, detents: &[f32], tolerance_px: f32) -> SplitPlace {
        let away = |detent: f32| (self.side_px[0] - detent * self.usable_px).abs();
        let is_open = !self.place.folded.contains(&true) && self.usable_px > 0.0 && tolerance_px.is_finite();
        let near = detents.iter().copied().filter(|&detent| is_open && tolerance_px > 0.0 && away(detent) <= tolerance_px);
        near.min_by(|&a, &b| away(a).total_cmp(&away(b))).map_or(self.place, |detent| self.open_at(detent))
    }

    /// The position of the divider for screen readers, in percent with a tenth: a step of a few pixels changes it also
    /// on a wide split.
    #[must_use]
    pub fn value_now(&self) -> f32 {
        percent(self.ratio_now())
    }

    /// The least value, or that of a side that is folded.
    #[must_use]
    pub fn value_min(&self) -> f32 {
        percent(self.min_ratio.min(self.ratio_now()))
    }

    /// The greatest value, or that beside a side that is folded.
    #[must_use]
    pub fn value_max(&self) -> f32 {
        percent(self.max_ratio.max(self.ratio_now()))
    }

    fn ratio_now(&self) -> f32 {
        match self.place.folded {
            _ if self.usable_px > 0.0 => self.side_px[0] / self.usable_px,
            [true, _] => 0.0,
            [false, true] => 1.0,
            [false, false] => self.place.ratio,
        }
    }
}

fn percent(ratio: f32) -> f32 {
    (ratio * 1000.0).round() / 10.0
}
