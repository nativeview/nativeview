//! Pure headless multi-snap-point, velocity-aware, drag-to-dismiss [`BottomSheetState`] state
//! machine with seamless inner-scroll handoff.

const EPS: f32 = 1e-4;

/// Snap detent representing the sheet's height as a fraction (`0.0..=1.0`) of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetDetent {
    /// Compact peek detent (`25%` of viewport height).
    Peek,
    /// Half-height detent (`50%` of viewport height).
    Half,
    /// Expanded near-full detent (`92%` of viewport height).
    Full,
    /// Custom viewport height fraction (clamped to `0.05..=1.0`).
    Custom(f32),
}

impl SheetDetent {
    /// Returns the normalized viewport height fraction in `0.05..=1.0`.
    #[inline]
    pub fn fraction(self) -> f32 {
        match self {
            Self::Peek => 0.25,
            Self::Half => 0.50,
            Self::Full => 0.92,
            Self::Custom(f) => {
                if f.is_finite() {
                    f.clamp(0.05, 1.0)
                } else {
                    0.50
                }
            }
        }
    }
}

/// Outcome of routing a vertical drag increment through [`BottomSheetState::handle_drag_delta`].
///
/// Screen-space convention: positive `dy` drags downward, negative `dy` drags upward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragHandoff {
    /// The sheet absorbed part or all of the drag gesture (plus any overflow passed to inner scroll).
    SheetMoved {
        /// New sheet height as a fraction of viewport height.
        height_fraction: f32,
        /// Vertical drag delta consumed by resizing the sheet.
        consumed_dy: f32,
        /// Remaining vertical delta forwarded to inner content scrolling.
        remaining_scroll_dy: f32,
    },
    /// The drag gesture was handed off entirely to the inner scroll container.
    InnerScroll {
        /// Vertical scroll delta forwarded to inner content.
        delta_y: f32,
    },
}

/// Resolution returned by [`BottomSheetState::end_drag`] after velocity & position snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetSnapOutcome {
    /// Sheet settled at a configured detent.
    Snapped {
        /// Index into [`BottomSheetState::detents`].
        index: usize,
        /// Target [`SheetDetent`].
        detent: SheetDetent,
        /// Resolved viewport height fraction.
        fraction: f32,
    },
    /// Sheet was dismissed below the lowest detent.
    Dismissed,
}

/// Headless multi-detent bottom-sheet state machine supporting velocity-aware flick snapping,
/// drag-to-dismiss, keyboard handle control, and seamless inner-scroll handoff.
#[derive(Debug, Clone, PartialEq)]
pub struct BottomSheetState {
    detents: Vec<SheetDetent>,
    active_index: usize,
    height_fraction: f32,
    viewport_height: f32,
    pub(crate) open: bool,
    dismissible: bool,
    flick_velocity_threshold: f32,
    pub(crate) dragging: bool,
}

impl BottomSheetState {
    /// Creates a new sheet state with `detents` sorted ascending by fraction. Falls back to
    /// `[Peek, Half, Full]` when `detents` is empty.
    pub fn new(detents: Vec<SheetDetent>, initial_detent: usize, viewport_height: f32) -> Self {
        let mut sorted = if detents.is_empty() {
            vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full]
        } else {
            detents
        };
        sorted.sort_by(|a, b| a.fraction().total_cmp(&b.fraction()));
        sorted.dedup_by(|a, b| (a.fraction() - b.fraction()).abs() <= EPS);

        let idx = initial_detent.min(sorted.len() - 1);
        let frac = sorted[idx].fraction();
        let vp_h = if viewport_height.is_finite() {
            viewport_height.max(1.0)
        } else {
            800.0
        };

        Self {
            detents: sorted,
            active_index: idx,
            height_fraction: frac,
            viewport_height: vp_h,
            open: true,
            dismissible: true,
            flick_velocity_threshold: 600.0,
            dragging: false,
        }
    }

    /// Configures whether dragging below the lowest detent can dismiss the sheet.
    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Sets the flick velocity threshold in logical pixels per second.
    pub fn with_flick_threshold(mut self, px_per_sec: f32) -> Self {
        if px_per_sec.is_finite() && px_per_sec > 0.0 {
            self.flick_velocity_threshold = px_per_sec;
        }
        self
    }

    /// Sets the initial open state.
    pub fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        if !open {
            self.dragging = false;
        }
        self
    }

    /// Returns `true` while the bottom sheet is open.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns `true` while a vertical drag gesture is actively resizing the sheet.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Returns the sorted, deduplicated list of configured [`SheetDetent`] stops.
    #[inline]
    pub fn detents(&self) -> &[SheetDetent] {
        &self.detents
    }

    /// Returns the index of the currently active detent.
    #[inline]
    pub fn active_index(&self) -> usize {
        self.active_index
    }

    /// Returns the currently active [`SheetDetent`].
    #[inline]
    pub fn active_detent(&self) -> SheetDetent {
        self.detents[self.active_index]
    }

    /// Returns the current sheet height as a fraction of viewport height.
    #[inline]
    pub fn height_fraction(&self) -> f32 {
        self.height_fraction
    }

    /// Returns the lowest configured detent fraction.
    #[inline]
    pub fn min_fraction(&self) -> f32 {
        self.detents[0].fraction()
    }

    /// Returns the highest configured detent fraction.
    #[inline]
    pub fn max_fraction(&self) -> f32 {
        self.detents[self.detents.len() - 1].fraction()
    }

    /// Returns the viewport height in logical pixels used for drag scaling.
    #[inline]
    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    /// Returns `true` when the sheet can be dismissed by dragging or pressing `Escape`.
    #[inline]
    pub fn is_dismissible(&self) -> bool {
        self.dismissible
    }

    /// Updates the viewport height in logical pixels (ignoring non-finite or non-positive values).
    pub fn set_viewport_height(&mut self, viewport_height: f32) {
        if viewport_height.is_finite() && viewport_height > 0.0 {
            self.viewport_height = viewport_height;
        }
    }

    /// Updates whether the sheet can be dismissed.
    pub fn set_dismissible(&mut self, dismissible: bool) {
        self.dismissible = dismissible;
    }

    /// Synchronizes `detents`, `viewport_height`, and `dismissible` when component props change
    /// without resetting an active drag or open state.
    pub fn sync_config(&mut self, detents: &[SheetDetent], viewport_height: f32, dismissible: bool) {
        self.set_viewport_height(viewport_height);
        self.dismissible = dismissible;

        const DEFAULT_DETENTS: [SheetDetent; 3] =
            [SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full];
        let target_slice = if detents.is_empty() {
            &DEFAULT_DETENTS[..]
        } else {
            detents
        };
        if target_slice == self.detents.as_slice() {
            return;
        }
        let mut sorted = target_slice.to_vec();
        sorted.sort_by(|a, b| a.fraction().total_cmp(&b.fraction()));
        sorted.dedup_by(|a, b| (a.fraction() - b.fraction()).abs() <= EPS);

        if sorted != self.detents {
            self.detents = sorted;
            self.active_index = self.active_index.min(self.detents.len() - 1);
            if !self.dragging {
                self.height_fraction = self.detents[self.active_index].fraction();
            } else {
                let min_drag_f = if self.dismissible {
                    0.0
                } else {
                    self.min_fraction() * 0.5
                };
                self.height_fraction = self.height_fraction.clamp(min_drag_f, self.max_fraction());
            }
        }
    }

    /// Drift-free vertical drag update computed directly from `(start_fraction, total_dy)` so
    /// dragging past `min`/`max` detents and reversing never accumulates clamping drift.
    pub fn set_drag_from_start(
        &mut self,
        start_fraction: f32,
        total_dy: f32,
        inner_scroll_top: f32,
    ) -> DragHandoff {
        if !self.open || !start_fraction.is_finite() || !total_dy.is_finite() {
            return DragHandoff::InnerScroll { delta_y: 0.0 };
        }
        let scroll_top = if inner_scroll_top.is_finite() {
            inner_scroll_top.max(0.0)
        } else {
            0.0
        };
        let max_f = self.max_fraction();
        let min_drag_f = if self.dismissible {
            0.0
        } else {
            self.min_fraction() * 0.5
        };
        if total_dy > 0.0 && scroll_top >= total_dy {
            if self.dragging {
                self.height_fraction = start_fraction.clamp(min_drag_f, max_f);
            }
            return DragHandoff::InnerScroll { delta_y: total_dy };
        }
        let effective_dy = if total_dy > 0.0 {
            total_dy - scroll_top
        } else {
            total_dy
        };
        self.dragging = true;
        self.height_fraction =
            (start_fraction - effective_dy / self.viewport_height).clamp(min_drag_f, max_f);
        DragHandoff::SheetMoved {
            height_fraction: self.height_fraction,
            consumed_dy: effective_dy,
            remaining_scroll_dy: if total_dy > 0.0 { scroll_top } else { 0.0 },
        }
    }

    /// Returns the current rendered sheet height in logical pixels (`0.0` when closed).
    #[inline]
    pub fn sheet_height_px(&self) -> f32 {
        if self.open {
            self.viewport_height * self.height_fraction
        } else {
            0.0
        }
    }

    /// Opens the sheet snapped to the detent at `index` (clamped to the valid range).
    pub fn open_at(&mut self, index: usize) {
        let idx = index.min(self.detents.len() - 1);
        self.active_index = idx;
        self.height_fraction = self.detents[idx].fraction();
        self.open = true;
        self.dragging = false;
    }

    /// Dismisses the sheet if it is open and dismissible; returns `true` if closed.
    pub fn dismiss(&mut self) -> bool {
        if !self.dismissible || !self.open {
            return false;
        }
        self.open = false;
        self.dragging = false;
        true
    }

    /// Processes an incremental vertical drag delta (`+dy` = downward, `-dy` = upward) with
    /// seamless handoff between sheet resizing and inner content scrolling.
    pub fn handle_drag_delta(&mut self, dy: f32, inner_scroll_top: f32) -> DragHandoff {
        if !self.open || !dy.is_finite() || dy.abs() <= EPS {
            return DragHandoff::InnerScroll { delta_y: 0.0 };
        }
        let scroll_top = if inner_scroll_top.is_finite() {
            inner_scroll_top.max(0.0)
        } else {
            0.0
        };
        let max_f = self.max_fraction();
        let min_drag_f = if self.dismissible {
            0.0
        } else {
            self.min_fraction() * 0.5
        };

        if dy > 0.0 {
            if scroll_top >= dy {
                return DragHandoff::InnerScroll { delta_y: dy };
            }
            let sheet_dy = dy - scroll_top;
            self.dragging = true;
            self.height_fraction =
                (self.height_fraction - sheet_dy / self.viewport_height).clamp(min_drag_f, max_f);
            DragHandoff::SheetMoved {
                height_fraction: self.height_fraction,
                consumed_dy: sheet_dy,
                remaining_scroll_dy: scroll_top,
            }
        } else {
            if self.height_fraction >= max_f - EPS {
                return DragHandoff::InnerScroll { delta_y: dy };
            }
            self.dragging = true;
            let needed_px = (max_f - self.height_fraction) * self.viewport_height;
            let upward_px = -dy;
            if upward_px <= needed_px {
                self.height_fraction =
                    (self.height_fraction + upward_px / self.viewport_height).clamp(min_drag_f, max_f);
                DragHandoff::SheetMoved {
                    height_fraction: self.height_fraction,
                    consumed_dy: dy,
                    remaining_scroll_dy: 0.0,
                }
            } else {
                self.height_fraction = max_f;
                DragHandoff::SheetMoved {
                    height_fraction: max_f,
                    consumed_dy: -needed_px,
                    remaining_scroll_dy: dy + needed_px,
                }
            }
        }
    }

    /// Resolves the final detent or dismissal when a drag finishes.
    ///
    /// `velocity_px_per_sec`: positive = downward flick, negative = upward flick.
    pub fn end_drag(&mut self, velocity_px_per_sec: f32) -> SheetSnapOutcome {
        self.dragging = false;
        let v = if velocity_px_per_sec.is_finite() {
            velocity_px_per_sec
        } else {
            0.0
        };

        if v >= self.flick_velocity_threshold {
            let lower = self
                .detents
                .iter()
                .rposition(|d| d.fraction() < self.height_fraction - EPS);
            return match lower {
                Some(idx)
                    if !(self.dismissible
                        && v >= self.flick_velocity_threshold * 2.5
                        && idx == 0
                        && self.height_fraction
                            <= self.detents[1 % self.detents.len()].fraction()) =>
                {
                    self.snap_to(idx)
                }
                None if self.dismissible => {
                    self.open = false;
                    SheetSnapOutcome::Dismissed
                }
                Some(idx) => self.snap_to(idx),
                None => self.snap_to(0),
            };
        }

        if v <= -self.flick_velocity_threshold {
            let higher = self
                .detents
                .iter()
                .position(|d| d.fraction() > self.height_fraction + EPS)
                .unwrap_or(self.detents.len() - 1);
            return self.snap_to(higher);
        }

        if self.dismissible && self.height_fraction < self.min_fraction() * 0.5 {
            self.open = false;
            return SheetSnapOutcome::Dismissed;
        }

        self.snap_to(self.nearest_detent(self.height_fraction))
    }

    /// Index of the detent closest to `fraction` (first wins on ties).
    fn nearest_detent(&self, fraction: f32) -> usize {
        let dist = |i: usize| (self.detents[i].fraction() - fraction).abs();
        (1..self.detents.len()).fold(0, |best, i| if dist(i) < dist(best) { i } else { best })
    }

    /// Assistive-technology `SetNumericValue` on the `role="slider"` handle (`aria-valuenow` is a
    /// height percentage): snaps to the nearest detent, never dismisses. `None` when closed or the
    /// value is non-finite.
    pub fn set_value_percent(&mut self, percent: f64) -> Option<SheetSnapOutcome> {
        (self.open && percent.is_finite())
            .then(|| self.snap_to(self.nearest_detent((percent / 100.0) as f32)))
    }

    fn snap_to(&mut self, index: usize) -> SheetSnapOutcome {
        let idx = index.min(self.detents.len() - 1);
        self.active_index = idx;
        let detent = self.detents[idx];
        let frac = detent.fraction();
        self.height_fraction = frac;
        SheetSnapOutcome::Snapped {
            index: idx,
            detent,
            fraction: frac,
        }
    }

    /// Expands the sheet by one detent step.
    pub fn snap_next(&mut self) -> SheetSnapOutcome {
        let next = (self.active_index + 1).min(self.detents.len() - 1);
        self.snap_to(next)
    }

    /// Collapses the sheet by one detent step, or dismisses if already at the lowest detent and
    /// `dismissible == true`.
    pub fn snap_prev(&mut self) -> SheetSnapOutcome {
        if self.active_index > 0 {
            self.snap_to(self.active_index - 1)
        } else if self.dismissible {
            self.open = false;
            SheetSnapOutcome::Dismissed
        } else {
            self.snap_to(0)
        }
    }

    /// Accessible keyboard handler for the drag handle (`ArrowUp`, `ArrowDown`, `Home`, `End`).
    /// `Escape` is a runtime close request reaching the sheet's `onclose`.
    pub fn handle_key(&mut self, key: &str) -> Option<SheetSnapOutcome> {
        if !self.open {
            return None;
        }
        match key {
            "ArrowUp" => Some(self.snap_next()),
            "ArrowDown" => Some(self.snap_prev()),
            "Home" => Some(self.snap_to(0)),
            "End" => Some(self.snap_to(self.detents.len() - 1)),
            _ => None,
        }
    }
}
