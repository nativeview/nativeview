//! The sizes of a [`super::SplitPane`]: its bounds, its ratio, and whether the primary pane is collapsed. What people do to
//! the divider is in [`nativeview_primitives::split_divider`].

use nativeview_abi::num::finite_non_neg_f32;
use nativeview_primitives::{SplitMetrics, SplitPlace};

use crate::focus::Orientation;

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

/// Two panes along an axis: how large they may be and are, and whether the primary one is collapsed.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitPaneState {
    orientation: Orientation,
    container_size: f32,
    divider_size: f32,
    /// Also the one that a collapsed pane opens with.
    primary_ratio: f32,
    default_ratio: f32,
    min_primary: SplitBound,
    max_primary: Option<SplitBound>,
    min_secondary: SplitBound,
    collapsible: bool,
    collapse_threshold_px: Option<f32>,
    collapsed: bool,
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
            min_primary: SplitBound::Pixels(0.0),
            max_primary: None,
            min_secondary: SplitBound::Pixels(0.0),
            collapsible: true,
            collapse_threshold_px: None,
            collapsed: false,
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

    /// Sets the size of the primary pane below which a drag collapses it, in logical pixels. `0` never does,
    /// and `None` stands for half of its least size.
    pub fn set_collapse_threshold_px(&mut self, threshold: Option<f32>) {
        self.collapse_threshold_px = threshold.map(finite_non_neg_f32);
    }

    /// The size of the primary pane below which a drag collapses it. 0 when a drag never does.
    pub fn collapse_threshold_px(&self) -> f32 {
        if self.collapsible { self.collapse_threshold_px.unwrap_or_else(|| self.half_least_px()) } else { 0.0 }
    }

    fn half_least_px(&self) -> f32 {
        self.effective_bounds_px().0 * 0.5
    }

    /// What the divider needs to know.
    pub fn metrics(&self) -> SplitMetrics {
        let usable_px = self.usable_size();
        let (min_px, max_px) = self.effective_bounds_px();
        let ratio = |px: f32| if usable_px > 0.0 { px / usable_px } else { 0.0 };
        let threshold = self.collapse_threshold_px();
        // A collapsed pane also opens without a threshold, once the divider is clearly dragged away from the edge.
        let fold_below_px = if self.collapsed { threshold.max(self.half_least_px()) } else { threshold };
        SplitMetrics {
            place: SplitPlace { ratio: self.primary_ratio, folded: [self.collapsed, false] },
            default_ratio: self.default_ratio,
            min_ratio: ratio(min_px),
            max_ratio: ratio(max_px),
            usable_px,
            side_px: [self.primary_px(), self.secondary_px()],
            foldable: [self.collapsible, false],
            fold_below_px: [fold_below_px, 0.0],
        }
    }

    /// Puts the divider at `place`. Returns `true` if the panes have other sizes then.
    pub fn put(&mut self, place: SplitPlace) -> bool {
        let before = (self.collapsed, self.primary_px());
        self.primary_ratio = place.ratio.clamp(0.0, 1.0);
        self.collapsed = place.folded[0] && self.collapsible;
        self.collapsed != before.0 || (self.primary_px() - before.1).abs() > 1e-4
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

    /// Sets primary pane size in logical pixels, uncollapsing if needed and clamping to bounds.
    pub fn set_primary_px(&mut self, px: f32) -> f32 {
        let usable = self.usable_size();
        if usable <= 0.0 {
            return 0.0;
        }
        self.collapsed = false;
        let (min_p, max_p) = self.effective_bounds_px();
        let clamped = if px.is_finite() { px } else { min_p }.clamp(min_p, max_p);
        self.primary_ratio = (clamped / usable).clamp(0.0, 1.0);
        clamped
    }

    /// Collapses the primary pane to `0px`, remembering the previous ratio for [`Self::restore`].
    pub fn collapse(&mut self) -> bool {
        if !self.collapsible || self.collapsed {
            return false;
        }
        self.collapsed = true;
        true
    }

    /// Restores the primary pane from its collapsed state to the saved ratio (clamped to bounds).
    pub fn restore(&mut self) -> bool {
        if !self.collapsed {
            return false;
        }
        self.collapsed = false;
        self.reclamp();
        true
    }

    fn reclamp(&mut self) {
        let usable = self.usable_size();
        if usable <= 0.0 || self.collapsed {
            return;
        }
        let (min_p, max_p) = self.effective_bounds_px();
        let clamped = (self.primary_ratio * usable).clamp(min_p, max_p);
        self.primary_ratio = (clamped / usable).clamp(0.0, 1.0);
    }
}
