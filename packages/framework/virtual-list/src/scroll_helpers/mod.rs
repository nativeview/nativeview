//! Zero-allocation scroll helpers: [`VelocityTracker`], [`CoordMapper`], [`EdgeLatch`], and
//! [`ViewabilityTracker`].

pub mod coord_mapper;
pub mod velocity;

pub use coord_mapper::{CoordMapper, DEFAULT_PAGE_SPAN_PX, DEFAULT_WEB_MAX_SAFE_SCROLL_PX};
pub use velocity::{OverscanConfig, PrefetchConfig, TravelDirection, VelocityTracker};

use crate::estimator::ItemKey;
use crate::layout::PlacedItem;
use crate::px::{Px16, Px16Sum};

/// Threshold specification for [`EdgeLatch`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeThreshold {
    /// Fixed logical pixel distance.
    Px(Px16),
    /// Fraction of viewport main-axis length (e.g. `0.5` = half a screen).
    ViewportFraction(f32),
}

impl EdgeThreshold {
    /// Resolves threshold to `Px16` for `viewport_main_px16`.
    #[inline]
    pub fn resolve(self, viewport_main_px16: Px16) -> Px16 {
        match self {
            Self::Px(px) => px,
            Self::ViewportFraction(frac) => viewport_main_px16.scale_f64(f64::from(frac.max(0.0))),
        }
    }
}

/// Configuration for [`EdgeLatch`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeLatchConfig {
    /// Distance from start edge triggering `start_reached`.
    pub start_threshold: EdgeThreshold,
    /// Distance from end edge triggering `end_reached`.
    pub end_threshold: EdgeThreshold,
    /// Extra exit distance required before re-arming a latched edge (prevents oscillation).
    pub hysteresis_px16: Px16,
}

impl Default for EdgeLatchConfig {
    fn default() -> Self {
        Self {
            start_threshold: EdgeThreshold::ViewportFraction(0.5),
            end_threshold: EdgeThreshold::ViewportFraction(0.5),
            hysteresis_px16: Px16::from_px_u32(32),
        }
    }
}

/// One-shot edge events emitted by [`EdgeLatch::update`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeEvents {
    /// `true` on the transition into the start threshold.
    pub start_reached: bool,
    /// `true` on the transition into the end threshold.
    pub end_reached: bool,
}

/// Hysteresis-latched start/end infinite-scroll trigger (zero allocations).
#[derive(Clone, Copy, Debug)]
pub struct EdgeLatch {
    config: EdgeLatchConfig,
    start_latched: bool,
    end_latched: bool,
    last_item_count: usize,
}

impl EdgeLatch {
    /// Creates an unlatched [`EdgeLatch`].
    pub const fn new(config: EdgeLatchConfig) -> Self {
        Self {
            config,
            start_latched: false,
            end_latched: false,
            last_item_count: 0,
        }
    }

    /// Re-arms latches when the dataset grows (e.g. a paginated fetch completed).
    pub fn on_dataset_changed(&mut self, new_item_count: usize) {
        if new_item_count > self.last_item_count {
            self.start_latched = false;
            self.end_latched = false;
        }
        self.last_item_count = new_item_count;
    }

    /// Manually resets both start and end latches.
    #[inline]
    pub fn reset(&mut self) {
        self.start_latched = false;
        self.end_latched = false;
    }

    /// Evaluates scroll geometry and returns any newly fired edge events.
    pub fn update(
        &mut self,
        scroll_offset_px16: Px16Sum,
        viewport_main_px16: Px16,
        total_extent_px16: Px16Sum,
        item_count: usize,
    ) -> EdgeEvents {
        if item_count > self.last_item_count {
            self.start_latched = false;
            self.end_latched = false;
        }
        self.last_item_count = item_count;

        if item_count == 0 {
            return EdgeEvents::default();
        }

        let start_thresh =
            Px16Sum::from_px16(self.config.start_threshold.resolve(viewport_main_px16));
        let end_thresh = Px16Sum::from_px16(self.config.end_threshold.resolve(viewport_main_px16));
        let hyst = Px16Sum::from_px16(self.config.hysteresis_px16);

        let max_scroll = total_extent_px16.saturating_sub_px16(viewport_main_px16);
        let dist_end = max_scroll.saturating_sub(scroll_offset_px16);

        let mut events = EdgeEvents::default();

        if !self.start_latched {
            if scroll_offset_px16 <= start_thresh {
                self.start_latched = true;
                events.start_reached = true;
            }
        } else if scroll_offset_px16 > start_thresh.saturating_add(hyst) {
            self.start_latched = false;
        }

        if !self.end_latched {
            if dist_end <= end_thresh {
                self.end_latched = true;
                events.end_reached = true;
            }
        } else if dist_end > end_thresh.saturating_add(hyst) {
            self.end_latched = false;
        }

        events
    }
}

/// Configuration for [`ViewabilityTracker`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewabilityConfig {
    /// Minimum fraction of an item's main-axis extent visible in the viewport (`0.0..=1.0`).
    pub min_visible_pct: f32,
    /// Minimum dwell time in milliseconds before emitting `viewable: true`.
    pub min_dwell_ms: u64,
}

impl Default for ViewabilityConfig {
    fn default() -> Self {
        Self {
            min_visible_pct: 0.5,
            min_dwell_ms: 250,
        }
    }
}

/// Viewability transition event emitted by [`ViewabilityTracker::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewabilityEvent {
    /// Item identity key.
    pub key: ItemKey,
    /// Item index at the time of transition.
    pub index: usize,
    /// `true` when item satisfied visibility + dwell; `false` when it left visibility.
    pub viewable: bool,
}

#[derive(Clone, Copy, Debug)]
struct TrackedEntry {
    key: ItemKey,
    index: usize,
    entered_ms: u64,
    last_gen: u32,
    reported_viewable: bool,
}

/// Tracks items meeting `min_visible_pct` for `min_dwell_ms` with zero steady-state allocations.
#[derive(Clone, Debug)]
pub struct ViewabilityTracker {
    config: ViewabilityConfig,
    entries: Vec<TrackedEntry>,
    generation: u32,
}

impl ViewabilityTracker {
    /// Creates a tracker pre-sized for `capacity` simultaneously tracked items.
    pub fn with_capacity(config: ViewabilityConfig, capacity: usize) -> Self {
        Self {
            config: ViewabilityConfig {
                min_visible_pct: config.min_visible_pct.clamp(0.0, 1.0),
                min_dwell_ms: config.min_dwell_ms,
            },
            entries: Vec::with_capacity(capacity),
            generation: 0,
        }
    }

    /// Creates a tracker with default pre-allocation (64 visible entries).
    pub fn new(config: ViewabilityConfig) -> Self {
        Self::with_capacity(config, 64)
    }

    /// Number of items currently meeting the visibility percentage threshold.
    #[inline(always)]
    pub fn tracked_count(&self) -> usize {
        self.entries.len()
    }

    /// Clears all tracked entries while retaining buffer capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Evaluates visible items against `[viewport_start, viewport_end)` at `now_ms`, appending
    /// transition events into `events_out` with zero steady-state heap allocations.
    pub fn update(
        &mut self,
        placed: &[PlacedItem],
        viewport_start: Px16Sum,
        viewport_end: Px16Sum,
        now_ms: u64,
        events_out: &mut Vec<ViewabilityEvent>,
    ) {
        events_out.clear();
        self.generation = self.generation.wrapping_add(1);
        let cur_gen = self.generation;

        for item in placed {
            let item_size = u64::from(item.main_size_px16.raw());
            if item_size == 0 {
                continue;
            }
            let start = item.main_offset_px16.max(viewport_start);
            let end = item.main_end_px16().min(viewport_end);
            if end <= start {
                continue;
            }
            let visible_raw = end.raw() - start.raw();
            let pct = (visible_raw as f64 / item_size as f64) as f32;
            if pct + 1e-6 < self.config.min_visible_pct {
                continue;
            }

            if let Some(entry) = self.entries.iter_mut().find(|e| e.key == item.key) {
                entry.index = item.index;
                entry.last_gen = cur_gen;
                if !entry.reported_viewable
                    && now_ms.saturating_sub(entry.entered_ms) >= self.config.min_dwell_ms
                {
                    entry.reported_viewable = true;
                    events_out.push(ViewabilityEvent {
                        key: item.key,
                        index: item.index,
                        viewable: true,
                    });
                }
            } else {
                let immediate = self.config.min_dwell_ms == 0;
                self.entries.push(TrackedEntry {
                    key: item.key,
                    index: item.index,
                    entered_ms: now_ms,
                    last_gen: cur_gen,
                    reported_viewable: immediate,
                });
                if immediate {
                    events_out.push(ViewabilityEvent {
                        key: item.key,
                        index: item.index,
                        viewable: true,
                    });
                }
            }
        }

        // Sweep departed entries in-place without allocating.
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].last_gen != cur_gen {
                let departed = self.entries.swap_remove(i);
                if departed.reported_viewable {
                    events_out.push(ViewabilityEvent {
                        key: departed.key,
                        index: departed.index,
                        viewable: false,
                    });
                }
            } else {
                i += 1;
            }
        }
    }
}
