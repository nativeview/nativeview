//! Read-only state/geometry queries and open/close/detent-sorting transitions for [`SheetState`].

use nativeview_physics::SpringState;
use nativeview_tables::LayoutDirection;

use super::dock::SheetCloseKind;
use super::drag::AxisLock;
use super::edge::{MIN_SHEET_EXTENT_PX, SheetDetent, sort_dedup_detents};
use super::state::{EPS, MAX_SHEET_DETENTS, SheetLifecycleState, SheetState};

impl SheetState {
    /// Whether the sheet is logically open.
    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }
    /// Whether the sheet should remain mounted (open or finishing a close animation).
    #[inline]
    pub const fn is_mounted(&self) -> bool {
        self.open || !matches!(self.lifecycle, SheetLifecycleState::Closed)
    }
    /// Whether an active pointer drag is controlling the sheet.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }
    /// Whether any spring or open/close lifecycle transition is still in flight.
    #[inline]
    pub fn is_animating(&self) -> bool {
        if self.dragging || self.pending_drag {
            return false;
        }
        !self.progress_spring.is_settled(&self.config.spring)
            || !self.extent_spring.is_settled(&self.config.spring)
            || !self.overscroll_spring.is_settled(&self.config.spring)
            || matches!(
                self.lifecycle,
                SheetLifecycleState::Opening | SheetLifecycleState::Closing
            )
    }
    /// Current sheet lifecycle state.
    #[inline]
    pub const fn lifecycle(&self) -> SheetLifecycleState {
        self.lifecycle
    }

    /// Normalized open progress in `0.0..=1.0` (`0.0` = closed, `1.0` = fully open).
    #[inline]
    pub fn progress(&self) -> f32 {
        self.progress.clamp(0.0, 1.0)
    }

    /// Current opacity (`0.0..=1.0`): under `reduced_motion` cross-fades with `progress`, under
    /// full motion stays `1.0` while visible (or fades gently near `0`).
    #[inline]
    pub fn opacity(&self) -> f32 {
        if self.reduced_motion {
            self.progress.clamp(0.0, 1.0)
        } else if self.lifecycle == SheetLifecycleState::Closed {
            0.0
        } else {
            1.0
        }
    }

    /// Active sorted detents slice.
    #[inline]
    pub fn detents(&self) -> &[SheetDetent] {
        &self.detents[..self.detent_len as usize]
    }
    /// Number of configured detents (`>= 1`).
    #[inline]
    pub const fn detent_count(&self) -> usize {
        self.detent_len as usize
    }
    /// Index of the active detent.
    #[inline]
    pub const fn active_index(&self) -> usize {
        self.active_index
    }
    /// Currently active [`SheetDetent`].
    #[inline]
    pub fn active_detent(&self) -> SheetDetent {
        self.detents[self.active_index.min(self.detent_count().saturating_sub(1))]
    }
    /// Whether the single configured detent uses [`SheetDetent::FitContent`].
    #[inline]
    pub fn is_fit_content_only(&self) -> bool {
        self.detent_count() == 1 && self.detents[0].is_fit_content()
    }

    /// Resolved logical px extent of detent `index` (clamped by `max_extent_cap_px` if set; uses
    /// fallback `800.0` viewport while unmeasured so drag/flick travel math never collapses).
    #[inline]
    pub fn detent_px(&self, index: usize) -> f32 {
        let idx = index.min(self.detent_count().saturating_sub(1));
        let px = self.detents[idx].resolve_px(self.viewport_extent, self.content_extent);
        self.config.max_extent_cap_px.map_or(px, |cap| px.min(cap))
    }

    /// Minimum detent extent in px.
    #[inline]
    pub fn min_extent_px(&self) -> f32 {
        self.detent_px(0)
    }
    /// Maximum detent extent in px.
    #[inline]
    pub fn max_extent_px(&self) -> f32 {
        self.detent_px(self.detent_count().saturating_sub(1))
    }

    /// Minimum detent viewport fraction (`0.05..=1.0`).
    #[inline]
    pub fn min_fraction(&self) -> f32 {
        if !self.viewport_measured {
            return self.detents[0].fraction();
        }
        (self.min_extent_px() / self.viewport_extent).clamp(0.05, 1.0)
    }

    /// Maximum detent viewport fraction (`0.05..=1.0`).
    #[inline]
    pub fn max_fraction(&self) -> f32 {
        if !self.viewport_measured {
            return self.detents[self.detent_count().saturating_sub(1)].fraction();
        }
        (self.max_extent_px() / self.viewport_extent).clamp(0.05, 1.0)
    }

    /// Current rendered sheet extent in logical px along the edge axis (`0.0` when closed).
    #[inline]
    pub fn extent_px(&self) -> f32 {
        if self.is_mounted() {
            if self.viewport_measured {
                self.extent_px
                    .max(MIN_SHEET_EXTENT_PX.min(self.viewport_extent))
            } else {
                self.extent_px
            }
        } else {
            0.0
        }
    }

    /// Currently visible height (in logical px) obstructing the bottom edge of the viewport.
    ///
    /// Returns `0.0` when closed, unmounted, or anchored to a non-bottom edge. Tracks detents,
    /// interactive drags, and open/close springs 1:1 so active anchors scroll clear of `Peek`/`Half`.
    #[inline]
    pub fn visible_obstruction_px(&self) -> f32 {
        if !self.is_mounted() || self.config.edge != super::edge::SheetEdge::Bottom {
            return 0.0;
        }
        let total = (self.extent_px() + self.config.extra_extent_px).max(0.0);
        let visible = if self.reduced_motion {
            total * self.progress.clamp(0.0, 1.0)
        } else {
            (total - self.slide_offset_px().max(0.0)).max(0.0)
        };
        if self.viewport_measured && self.viewport_extent > 1.0 {
            visible.clamp(0.0, self.viewport_extent)
        } else {
            visible.max(0.0)
        }
    }

    /// Current sheet extent as a fraction of viewport extent along the edge axis.
    #[inline]
    pub fn extent_fraction(&self) -> f32 {
        if !self.viewport_measured {
            return self.active_detent().fraction();
        }
        (self.extent_px / self.viewport_extent).clamp(0.0, 1.0)
    }

    /// Current viewport extent in logical px along the edge axis (`800.0` fallback while unmeasured).
    #[inline]
    pub const fn viewport_extent(&self) -> f32 {
        self.viewport_extent
    }
    /// Returns `true` once a live viewport extent (`> 1.0` px) has been measured.
    #[inline]
    pub const fn has_measured_viewport(&self) -> bool {
        self.viewport_measured
    }
    /// Whether the sheet is dismissible.
    #[inline]
    pub const fn is_dismissible(&self) -> bool {
        self.config.dismissible
    }

    /// Current signed slide offset in logical px along the dismiss axis.
    ///
    /// - Under `reduced_motion`, always returns `0.0` (no sliding motion).
    /// - Under full motion for [`SheetCloseKind::Edge`], equals
    ///   `(1.0 - progress) * (extent_px + extra_extent_px + edge_inset_px) + rubber_band_offset`.
    #[inline]
    pub fn slide_offset_px(&self) -> f32 {
        if self.reduced_motion {
            return 0.0;
        }
        let travel = if self.transition_kind == SheetCloseKind::Edge {
            self.extent_px + self.config.extra_extent_px + self.config.edge_inset_px
        } else {
            self.extent_px
        };
        let base_slide = (1.0 - self.progress.clamp(0.0, 1.0)) * travel;
        base_slide + self.slide_offset_px
    }

    /// Physical `(translate_x, translate_y)` in logical px for the sheet panel's `Transform2D`.
    #[inline]
    pub fn translate_xy(&self, direction: LayoutDirection) -> (f32, f32) {
        self.config
            .edge
            .dismiss_offset_to_xy(direction, self.slide_offset_px())
    }

    /// Opens the sheet at detent `index`, springing from `progress = 0.0 -> 1.0` when `animate` is
    /// `true` or settling immediately at `1.0` when `animate` is `false`.
    pub fn open_at(&mut self, index: usize, animate: bool) {
        let kind = if self.docked {
            SheetCloseKind::Dock
        } else {
            SheetCloseKind::Edge
        };
        self.open_at_with_kind(index, animate, kind);
    }

    pub(super) fn open_at_with_kind(&mut self, index: usize, animate: bool, kind: SheetCloseKind) {
        self.set_active_index(index);
        let target_px = self.detent_px(self.active_index);
        self.open = true;
        self.docked = false;
        self.transition_kind = kind;
        self.dragging = false;
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        self.extent_px = target_px;
        self.extent_spring = SpringState::settled(target_px);
        if animate {
            let start = self.progress.clamp(0.0, 1.0);
            self.progress_spring =
                SpringState::with_velocity(start, self.progress_spring.velocity, 1.0);
            self.lifecycle = SheetLifecycleState::Opening;
        } else {
            self.progress = 1.0;
            self.progress_spring = SpringState::settled(1.0);
            self.lifecycle = SheetLifecycleState::Open;
        }
    }

    /// Closes the sheet, springing from current progress to `0.0` when `animate` is `true` or
    /// settling immediately to [`SheetLifecycleState::Closed`] when `animate` is `false`.
    pub fn close(&mut self, animate: bool, release_velocity_px_s: f32) {
        self.finish_collapse(false, SheetCloseKind::Edge, animate, release_velocity_px_s);
    }

    pub(super) fn finish_collapse(
        &mut self,
        docked: bool,
        kind: SheetCloseKind,
        animate: bool,
        release_velocity_px_s: f32,
    ) {
        self.open = false;
        self.docked = docked;
        self.transition_kind = kind;
        self.dragging = false;
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        if animate && self.progress > EPS {
            let denom = if kind == SheetCloseKind::Dock {
                self.dock_travel_px()
            } else {
                self.edge_total_slide_travel_px()
            };
            let vel_progress = if release_velocity_px_s.is_finite() {
                -(release_velocity_px_s / denom).clamp(-15.0, 15.0)
            } else {
                0.0
            };
            self.progress_spring = SpringState::with_velocity(self.progress, vel_progress, 0.0);
            self.lifecycle = SheetLifecycleState::Closing;
        } else {
            self.progress = 0.0;
            self.progress_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Closed;
        }
    }

    pub(super) fn set_detents_sorted(&mut self, detents: &[SheetDetent]) -> bool {
        let (prev_len, prev) = (self.detent_len, self.detents);
        if !self.viewport_measured {
            // Preserve distinct semantic detents while sorting ascending on the fallback viewport.
            let (mut buf, mut write) = ([SheetDetent::Half; MAX_SHEET_DETENTS], 0usize);
            for &d in detents.iter().take(MAX_SHEET_DETENTS) {
                if !buf[..write].contains(&d) {
                    buf[write] = d;
                    write += 1;
                }
            }
            if write == 0 {
                buf[0] = SheetDetent::Half;
                write = 1;
            }
            for i in 1..write {
                let (key, key_px) = (
                    buf[i],
                    buf[i].resolve_px(self.viewport_extent, self.content_extent),
                );
                let mut j = i;
                while j > 0
                    && buf[j - 1].resolve_px(self.viewport_extent, self.content_extent) > key_px
                {
                    buf[j] = buf[j - 1];
                    j -= 1;
                }
                buf[j] = key;
            }
            self.detents = buf;
            self.detent_len = write as u8;
            return prev_len != self.detent_len
                || prev[..write]
                    .iter()
                    .zip(&self.detents[..write])
                    .any(|(a, b)| a != b);
        }
        let (buf, write) = sort_dedup_detents::<MAX_SHEET_DETENTS>(
            detents,
            self.viewport_extent,
            self.content_extent,
        );
        self.detents = buf;
        self.detent_len = write as u8;
        prev_len != self.detent_len
            || prev[..write]
                .iter()
                .zip(&self.detents[..write])
                .any(|(a, b)| a != b)
    }
}
