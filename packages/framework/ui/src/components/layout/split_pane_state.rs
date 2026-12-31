//! Pure headless resizable split-pane state machine ([`SplitPaneState`] & [`SplitBound`])
//! supporting pixel or ratio constraints, collapse/restore memory, pointer drag deltas, and
//! accessible keyboard (`Arrow`/`Home`/`End`/`Enter`/`Space`) separator resizing.

use std::borrow::Cow;

use crate::focus::Orientation;

/// Detents as the functions below need them: ascending, unique and within `0.0..=1.0`.
pub(crate) fn sanitize_snap_detents(mut detents: Vec<f32>) -> Vec<f32> {
    detents.retain(|d| (0.0..=1.0).contains(d));
    detents.sort_by(f32::total_cmp);
    detents.dedup();
    detents
}

/// The detent after (`forward`) or before `ratio`.
pub(crate) fn step_ratio_detents(ratio: f32, detents: &[f32], forward: bool) -> Option<f32> {
    let mut detents = detents.iter().copied();
    if forward {
        detents.find(|&p| p > ratio + 0.01)
    } else {
        detents.rfind(|&p| p < ratio - 0.01)
    }
}

/// How near to a detent a divider has to be let go to snap to it, in logical pixels.
pub(crate) const DEFAULT_SNAP_TOLERANCE_PX: f32 = 8.0;

/// The detent nearest to `ratio`, or `ratio` itself when none is within `tolerance_px` on a split
/// of `usable_px`.
pub(crate) fn snap_ratio_to_detents(ratio: f32, detents: &[f32], tolerance_px: f32, usable_px: f32) -> f32 {
    if !tolerance_px.is_finite() || tolerance_px <= 0.0 {
        return ratio;
    }
    let distance = |detent: f32| (ratio - detent).abs() * usable_px;
    detents
        .iter()
        .copied()
        .filter(|&detent| usable_px > 0.0 && distance(detent) <= tolerance_px)
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(ratio)
}

/// Size constraint expressed either in logical pixels or as a fraction (`0.0..=1.0`) of the
/// usable split axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitBound {
    /// Fixed bound in logical pixels.
    Pixels(f32),
    /// Proportional bound (`0.0..=1.0`) of the usable split axis.
    Ratio(f32),
}

impl SplitBound {
    /// Resolves this bound into logical pixels against `usable_px`.
    #[inline]
    pub fn resolve(self, usable_px: f32) -> f32 {
        let usable = if usable_px.is_finite() {
            usable_px.max(0.0)
        } else {
            0.0
        };
        match self {
            Self::Pixels(px) => {
                if px.is_finite() {
                    px.max(0.0)
                } else {
                    0.0
                }
            }
            Self::Ratio(r) => {
                if r.is_finite() {
                    r.clamp(0.0, 1.0) * usable
                } else {
                    0.0
                }
            }
        }
    }
}

/// Headless resizable split-pane state machine supporting pixel or ratio constraints,
/// collapse/restore toggle, pointer drag delta updates, and keyboard resizing.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitPaneState {
    orientation: Orientation,
    container_size: f32,
    divider_size: f32,
    primary_ratio: f32,
    default_ratio: f32,
    snap_detents: Cow<'static, [f32]>,
    min_primary: SplitBound,
    max_primary: Option<SplitBound>,
    min_secondary: SplitBound,
    collapsible: bool,
    collapsed: bool,
    pre_collapse_ratio: f32,
}

impl SplitPaneState {
    /// Creates a split-pane state along `orientation` with total `container_size` and `initial_ratio`.
    pub fn new(orientation: Orientation, container_size: f32, initial_ratio: f32) -> Self {
        let size = if container_size.is_finite() {
            container_size.max(0.0)
        } else {
            0.0
        };
        let ratio = if initial_ratio.is_finite() {
            initial_ratio.clamp(0.0, 1.0)
        } else {
            0.5
        };
        Self {
            orientation,
            container_size: size,
            divider_size: 6.0,
            primary_ratio: ratio,
            default_ratio: ratio,
            snap_detents: Cow::Borrowed(&Self::SNAP_POINTS),
            min_primary: SplitBound::Pixels(0.0),
            max_primary: None,
            min_secondary: SplitBound::Pixels(0.0),
            collapsible: true,
            collapsed: false,
            pre_collapse_ratio: ratio,
        }
    }

    /// Sets the separator thickness in logical pixels and reclamps pane sizes.
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.divider_size = if divider_size.is_finite() {
            divider_size.max(0.0)
        } else {
            0.0
        };
        self.reclamp();
        self
    }

    /// Sets the minimum size bound for the primary pane.
    pub fn with_min_primary(mut self, bound: SplitBound) -> Self {
        self.min_primary = bound;
        self.reclamp();
        self
    }

    /// Sets the maximum size bound for the primary pane.
    pub fn with_max_primary(mut self, bound: SplitBound) -> Self {
        self.max_primary = Some(bound);
        self.reclamp();
        self
    }

    /// Sets the minimum size bound for the secondary pane.
    pub fn with_min_secondary(mut self, bound: SplitBound) -> Self {
        self.min_secondary = bound;
        self.reclamp();
        self
    }

    /// Configures whether the primary pane can collapse to `0px`.
    pub fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        if !collapsible && self.collapsed {
            self.collapsed = false;
            self.reclamp();
        }
        self
    }

    /// Replaces the snap detents (e.g. thirds, `Some(vec![1.0 / 3.0, 2.0 / 3.0])`). Values outside
    /// `0.0..=1.0` are left out; `None` brings back [`Self::SNAP_POINTS`].
    pub fn set_snap_detents(&mut self, detents: Option<Vec<f32>>) {
        self.snap_detents = detents.map_or(Cow::Borrowed(&Self::SNAP_POINTS), |custom| {
            Cow::Owned(sanitize_snap_detents(custom))
        });
    }

    /// Returns the currently configured proportional snap detents.
    #[inline]
    pub fn snap_detents(&self) -> &[f32] {
        &self.snap_detents
    }

    /// Returns the initial/default ratio restored by [`Self::reset_to_default`].
    #[inline]
    pub fn default_ratio(&self) -> f32 {
        self.default_ratio
    }

    /// Resets the split back to [`Self::default_ratio`] (uncollapsing if needed). Returns `true`
    /// when the ratio or collapsed state changed.
    pub fn reset_to_default(&mut self) -> bool {
        let was_collapsed = self.collapsed;
        let prev = self.primary_px();
        let next = self.set_primary_ratio(self.default_ratio);
        was_collapsed || (next - prev).abs() > 1e-4
    }

    /// Synchronizes component configuration props (`orientation`, `container_size`, `divider_size`,
    /// bounds, `collapsible`) without resetting user-resized `primary_ratio`.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_config(
        &mut self,
        orientation: Orientation,
        container_size: f32,
        divider_size: f32,
        min_primary: SplitBound,
        max_primary: Option<SplitBound>,
        min_secondary: SplitBound,
        collapsible: bool,
    ) {
        let next_size = if container_size.is_finite() {
            container_size.max(0.0)
        } else {
            0.0
        };
        let next_div = if divider_size.is_finite() {
            divider_size.max(0.0)
        } else {
            0.0
        };
        let changed = self.orientation != orientation
            || (self.container_size - next_size).abs() > 1e-3
            || (self.divider_size - next_div).abs() > 1e-3
            || self.min_primary != min_primary
            || self.max_primary != max_primary
            || self.min_secondary != min_secondary
            || self.collapsible != collapsible;
        if !changed {
            return;
        }
        self.orientation = orientation;
        self.container_size = next_size;
        self.divider_size = next_div;
        self.min_primary = min_primary;
        self.max_primary = max_primary;
        self.min_secondary = min_secondary;
        self.collapsible = collapsible;
        if !collapsible && self.collapsed {
            self.collapsed = false;
        }
        self.reclamp();
    }

    /// Returns the split axis [`Orientation`].
    #[inline]
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Returns the total container extent along the split axis in logical pixels.
    #[inline]
    pub fn container_size(&self) -> f32 {
        self.container_size
    }

    /// Returns the divider thickness in logical pixels.
    #[inline]
    pub fn divider_size(&self) -> f32 {
        self.divider_size
    }

    /// Returns `true` when the primary pane supports collapse/restore.
    #[inline]
    pub fn is_collapsible(&self) -> bool {
        self.collapsible
    }

    /// Returns `true` while the primary pane is collapsed to `0px`.
    #[inline]
    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    /// Returns the space available to both panes after subtracting divider thickness.
    #[inline]
    pub fn usable_size(&self) -> f32 {
        (self.container_size - self.divider_size).max(0.0)
    }

    /// Computes effective `(min_primary_px, max_primary_px)` after resolving `min_primary`,
    /// `max_primary`, and `min_secondary` against the current container size.
    pub fn effective_bounds_px(&self) -> (f32, f32) {
        let usable = self.usable_size();
        let min_p = self.min_primary.resolve(usable).clamp(0.0, usable);
        let min_s = self.min_secondary.resolve(usable).clamp(0.0, usable);
        let max_from_secondary = (usable - min_s).max(0.0);
        let max_p = match self.max_primary {
            Some(bound) => bound
                .resolve(usable)
                .clamp(0.0, usable)
                .min(max_from_secondary),
            None => max_from_secondary,
        };
        let eff_min = min_p.min(max_p);
        (eff_min, max_p)
    }

    /// Updates container extent and re-clamps the primary ratio cleanly.
    pub fn set_container_size(&mut self, container_size: f32) {
        self.container_size = if container_size.is_finite() {
            container_size.max(0.0)
        } else {
            0.0
        };
        self.reclamp();
    }

    /// Returns the current primary pane extent in logical pixels (`0.0` when collapsed).
    #[inline]
    pub fn primary_px(&self) -> f32 {
        if self.collapsed {
            return 0.0;
        }
        let usable = self.usable_size();
        let (min_p, max_p) = self.effective_bounds_px();
        (self.primary_ratio * usable).clamp(min_p, max_p)
    }

    /// Returns the current secondary pane extent in logical pixels.
    #[inline]
    pub fn secondary_px(&self) -> f32 {
        (self.usable_size() - self.primary_px()).max(0.0)
    }

    /// Returns the effective primary pane ratio (`0.0..=1.0`) of usable space.
    #[inline]
    pub fn primary_ratio(&self) -> f32 {
        let usable = self.usable_size();
        if usable <= 0.0 {
            0.0
        } else {
            (self.primary_px() / usable).clamp(0.0, 1.0)
        }
    }

    /// Canonical proportional snap detents (`25%`, `50%`, `75%`).
    pub const SNAP_POINTS: [f32; 3] = [0.25, 0.50, 0.75];

    /// Snaps the divider to the nearest of [`Self::snap_detents`] within `tolerance_px` logical
    /// pixels, inside the effective bounds. Returns `true` if it moved.
    pub fn snap_to_nearest_point(&mut self, tolerance_px: f32) -> bool {
        if self.collapsed {
            return false;
        }
        let cur = self.primary_ratio();
        let snapped = snap_ratio_to_detents(cur, &self.snap_detents, tolerance_px, self.usable_size());
        if (snapped - cur).abs() <= 1e-4 {
            return false;
        }
        let prev = self.primary_px();
        let next = self.set_primary_ratio(snapped);
        (next - prev).abs() > 1e-4
    }

    /// Steps to the next (`forward == true`) or previous (`forward == false`) configured
    /// [`Self::snap_detents`] detent beyond the current ratio. Returns `true` if the ratio moved.
    pub fn step_snap_point(&mut self, forward: bool) -> bool {
        let cur = self.primary_ratio();
        if let Some(pt) = step_ratio_detents(cur, &self.snap_detents, forward) {
            let prev = self.primary_px();
            let next = self.set_primary_ratio(pt);
            (next - prev).abs() > 1e-4
        } else {
            false
        }
    }

    /// Sets primary pane size in logical pixels, uncollapsing if needed and clamping to bounds.
    pub fn set_primary_px(&mut self, px: f32) -> f32 {
        let usable = self.usable_size();
        if usable <= 0.0 {
            self.primary_ratio = 0.0;
            return 0.0;
        }
        self.collapsed = false;
        let (min_p, max_p) = self.effective_bounds_px();
        let clamped = if px.is_finite() { px } else { min_p }.clamp(min_p, max_p);
        self.primary_ratio = (clamped / usable).clamp(0.0, 1.0);
        self.pre_collapse_ratio = self.primary_ratio;
        clamped
    }

    /// Sets primary pane ratio (`0.0..=1.0`), uncollapsing if needed and clamping to bounds.
    pub fn set_primary_ratio(&mut self, ratio: f32) -> f32 {
        let r = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.set_primary_px(r * self.usable_size())
    }

    /// Applies an incremental pointer drag delta along the split axis (`+delta` grows primary).
    pub fn apply_drag_delta(&mut self, delta_px: f32) -> f32 {
        if !delta_px.is_finite() || delta_px == 0.0 {
            return self.primary_px();
        }
        if self.collapsed {
            if delta_px > 0.0 {
                return self.set_primary_px(delta_px);
            }
            return 0.0;
        }
        let next = self.primary_px() + delta_px;
        self.set_primary_px(next)
    }

    /// Collapses the primary pane to `0px`, remembering the previous ratio for [`Self::restore`].
    pub fn collapse(&mut self) -> bool {
        if !self.collapsible || self.collapsed {
            return false;
        }
        self.pre_collapse_ratio = self.primary_ratio;
        self.collapsed = true;
        true
    }

    /// Restores the primary pane from its collapsed state to the saved ratio (clamped to bounds).
    pub fn restore(&mut self) -> bool {
        if !self.collapsed {
            return false;
        }
        self.collapsed = false;
        self.primary_ratio = self.pre_collapse_ratio;
        self.reclamp();
        true
    }

    /// Toggles collapsed state; returns the new `is_collapsed()` value.
    pub fn toggle_collapse(&mut self) -> bool {
        if self.collapsed {
            self.restore();
        } else {
            self.collapse();
        }
        self.collapsed
    }

    /// Handles keyboard separator resizing:
    /// - Horizontal: `ArrowLeft` / `ArrowRight`
    /// - Vertical: `ArrowUp` / `ArrowDown`
    /// - `Home` -> jump to minimum primary size
    /// - `End` -> jump to maximum primary size
    /// - `Enter` / `Space` -> toggle collapse (when collapsible)
    pub fn handle_key(&mut self, key: &str, step_px: f32) -> bool {
        let step = if step_px.is_finite() && step_px > 0.0 {
            step_px
        } else {
            16.0
        };
        match (self.orientation, key) {
            (Orientation::Horizontal, "ArrowLeft") | (Orientation::Vertical, "ArrowUp") => {
                let prev = self.primary_px();
                let next = self.apply_drag_delta(-step);
                (next - prev).abs() > 1e-4
            }
            (Orientation::Horizontal, "ArrowRight") | (Orientation::Vertical, "ArrowDown") => {
                let prev = self.primary_px();
                let next = self.apply_drag_delta(step);
                (next - prev).abs() > 1e-4
            }
            (_, "Home") => {
                let (min_p, _) = self.effective_bounds_px();
                let prev = self.primary_px();
                let was_collapsed = self.collapsed;
                let next = self.set_primary_px(min_p);
                was_collapsed || (next - prev).abs() > 1e-4
            }
            (_, "End") => {
                let (_, max_p) = self.effective_bounds_px();
                let prev = self.primary_px();
                let was_collapsed = self.collapsed;
                let next = self.set_primary_px(max_p);
                was_collapsed || (next - prev).abs() > 1e-4
            }
            (_, "Enter" | " " | "Space") if self.collapsible => {
                let prev = self.collapsed;
                self.toggle_collapse() != prev
            }
            (_, "Delete" | "Backspace") => self.reset_to_default(),
            _ => false,
        }
    }

    /// Integer percentage (`0..=100`) for `aria-valuenow`.
    pub fn aria_value_now(&self) -> i32 {
        (self.primary_ratio() * 100.0).round() as i32
    }

    /// Integer percentage (`0..=100`) for `aria-valuemin`.
    /// When collapse is enabled, `0` is reachable via collapse so `aria-valuemin` reports `0`.
    pub fn aria_value_min(&self) -> i32 {
        if self.collapsible {
            return 0;
        }
        let usable = self.usable_size();
        if usable <= 0.0 {
            0
        } else {
            let (min_p, _) = self.effective_bounds_px();
            ((min_p / usable).clamp(0.0, 1.0) * 100.0).round() as i32
        }
    }

    /// Integer percentage (`0..=100`) for `aria-valuemax`.
    pub fn aria_value_max(&self) -> i32 {
        let usable = self.usable_size();
        if usable <= 0.0 {
            100
        } else {
            let (_, max_p) = self.effective_bounds_px();
            ((max_p / usable).clamp(0.0, 1.0) * 100.0).round() as i32
        }
    }

    fn reclamp(&mut self) {
        let usable = self.usable_size();
        if usable <= 0.0 {
            return;
        }
        let (min_p, max_p) = self.effective_bounds_px();
        let clamped = (self.primary_ratio * usable).clamp(min_p, max_p);
        self.primary_ratio = (clamped / usable).clamp(0.0, 1.0);
    }
}
