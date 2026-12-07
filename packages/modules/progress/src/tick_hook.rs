//! Zero-allocation [`FrameTickHook`] for timer-interval [`Progress`] (`nv.progress`) bars.
//!
//! Computes exact `TickDemand::AfterMs(delay_ms)` (`250..=1000 ms`, clamped to remaining interval)
//! for active timer-interval rows (`ProgressRef::has_timer_interval`), returns [`TickDemand::Idle`]
//! when every progress bar is determinate, indeterminate, finished, or absent, and marks active
//! rows paint-dirty on due ticks with zero heap allocations.

use nativeview_engine::{FrameTickHook, TickDemand, WallClock};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};

use crate::Progress;

/// Computes the next repaint delay in milliseconds for one timer-interval [`Progress`] row at
/// `wall_ms` (Unix epoch milliseconds), or `None` when determinate, indeterminate, or finished.
#[inline]
pub fn next_progress_tick_ms(
    indeterminate: bool,
    timer_start_s: i64,
    timer_end_s: i64,
    wall_ms: i64,
) -> Option<u32> {
    if indeterminate || timer_end_s <= timer_start_s {
        return None;
    }
    let start_ms = i128::from(timer_start_s) * 1_000;
    let end_ms = i128::from(timer_end_s) * 1_000;
    let now = i128::from(wall_ms);
    if now >= end_ms {
        return None;
    }
    if now < start_ms {
        let until_start = (start_ms - now).clamp(1, i128::from(u32::MAX)) as u32;
        return Some(until_start);
    }
    let span_s = (i128::from(timer_end_s) - i128::from(timer_start_s)) as u128;
    let remaining_ms = (end_ms - now) as u128;
    let cadence_ms: u128 = if span_s <= 15 || remaining_ms <= 5_000 {
        250
    } else if span_s <= 120 {
        500
    } else {
        let sub_ms = wall_ms.rem_euclid(1_000) as u128;
        1_000 - sub_ms
    };
    let delay = cadence_ms.min(remaining_ms).clamp(1, 1_000) as u32;
    Some(delay)
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EpochMs(i64);

/// Production [`FrameTickHook`] for timer-interval [`Progress`] (`nv.progress`) rows.
///
/// # Examples
///
/// ```rust
/// use nativeview_engine::{FrameTickHook, TickDemand};
/// use nativeview_progress::{ProgressTickHook, ProgressValue};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// ProgressValue { timer_start_s: 1_000, timer_end_s: 1_010, ..Default::default() }
///     .write(&mut tx, node);
/// tx.commit_into(&mut ChangeSet::default());
///
/// let mut hook = ProgressTickHook::with_epoch_offset_ms(1_000_000);
/// let mut tx = store.tx();
/// assert_eq!(hook.tick(&mut tx, 0.016, 500), TickDemand::AfterMs(250));
/// ```
#[derive(Debug, Clone)]
pub struct ProgressTickHook {
    clock: WallClock,
    last_demand: TickDemand,
    last_tick_wall_ms: Option<EpochMs>,
    self_dirty_frame: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for ProgressTickHook {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgressTickHook {
    /// Creates a hook using the native system wall clock ([`WallClock::system`]).
    ///
    /// On `wasm32`, construct via [`Self::with_wall_clock`] or [`Self::with_epoch_offset_ms`].
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub const fn new() -> Self {
        Self::with_wall_clock(WallClock::system())
    }

    /// Creates a hook backed by an explicit [`WallClock`] (works on all targets including `wasm32`).
    #[inline]
    pub const fn with_wall_clock(clock: WallClock) -> Self {
        Self {
            clock,
            last_demand: TickDemand::NextFrame,
            last_tick_wall_ms: None,
            self_dirty_frame: 0,
        }
    }

    /// Creates a deterministic hook where monotonic `now_ms` maps to
    /// `epoch_ms_at_zero + now_ms` (ideal for tests and `wasm32`).
    #[inline]
    pub const fn with_epoch_offset_ms(epoch_ms_at_zero: i64) -> Self {
        Self::with_wall_clock(WallClock::offset_ms(epoch_ms_at_zero))
    }
}

impl FrameTickHook for ProgressTickHook {
    #[inline]
    fn demand(&self) -> TickDemand {
        self.last_demand
    }

    #[inline]
    fn demand_on_commit(&self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        if self.self_dirty_frame != 0 && changes.frame == self.self_dirty_frame {
            return self.last_demand;
        }
        let has_rows = !store.row_owners::<Progress>().is_empty();
        if !has_rows {
            return if self.last_demand == TickDemand::Idle {
                TickDemand::Idle
            } else {
                TickDemand::NextFrame
            };
        }
        if changes.table(Progress::slot()).is_some() {
            return TickDemand::NextFrame;
        }
        self.last_demand
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, _dt_s: f32, now_ms: u64) -> TickDemand {
        let wall_ms = self.clock.now_epoch_ms(now_ms);
        let prev_ms = self.last_tick_wall_ms.map(|e| e.0);
        let advanced = prev_ms.is_some_and(|p| wall_ms > p);

        let mut earliest_ms: Option<u32> = None;
        let mut dirtied_any = false;
        let count = tx.store().row_owners::<Progress>().len();
        for i in 0..count {
            let id = tx.store().row_owners::<Progress>()[i];
            let Some(row) = tx.store().try_row::<Progress>(id) else {
                continue;
            };
            if !row.has_timer_interval() {
                continue;
            }
            let start_s = row.timer_start_s();
            let end_s = row.timer_end_s();
            let next_ms = next_progress_tick_ms(false, start_s, end_s, wall_ms);
            if let Some(delay) = next_ms {
                earliest_ms = Some(match earliest_ms {
                    Some(cur) => cur.min(delay),
                    None => delay,
                });
            }
            if advanced {
                let start_ms = i128::from(start_s) * 1_000;
                let end_ms = i128::from(end_s) * 1_000;
                let prev = i128::from(prev_ms.unwrap_or(wall_ms));
                let cur = i128::from(wall_ms);
                // Mark dirty while active or on the exact finishing boundary.
                if cur >= start_ms && prev < end_ms {
                    tx.mark_table_paint_dirty::<Progress>(id);
                    dirtied_any = true;
                }
            }
        }

        self.last_tick_wall_ms = Some(EpochMs(wall_ms));
        if dirtied_any {
            self.self_dirty_frame = tx.store().frame() + 1;
        }
        let next = match earliest_ms {
            Some(ms) => TickDemand::AfterMs(ms).normalize(),
            None => TickDemand::Idle,
        };
        self.last_demand = next;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProgressValue;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    nativeview_test_support::install_counting_allocator!();

    #[test]
    fn progress_tick_hook_cadence_no_spurious_wake_expiry_and_zero_alloc() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        store.tx().commit_into(&mut changes);
        let mut hook = ProgressTickHook::with_epoch_offset_ms(1_000_000);

        // 1. Empty store -> Idle.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 0), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }

        // 2. Determinate and indeterminate bars -> Idle, and unrelated commits NEVER wake!
        let (det_node, ind_node) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            ProgressValue { value: 0.4, total: 1.0, ..Default::default() }.write(&mut tx, a);
            ProgressValue { indeterminate: true, timer_start_s: 1_000, timer_end_s: 1_100, ..Default::default() }.write(&mut tx, b);
            tx.commit_into(&mut changes);
            (a, b)
        };
        assert_eq!(hook.demand_on_commit(&store, &changes), TickDemand::NextFrame);
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 100), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }
        {
            let mut tx = store.tx();
            let plain = tx.create();
            tx.set_children(NodeId::ROOT, &[det_node, ind_node, plain]);
            tx.commit_into(&mut changes);
        }
        assert_eq!(
            hook.demand_on_commit(&store, &changes),
            TickDemand::Idle,
            "unrelated commits must never wake determinate Progress rows"
        );

        // 3. Long timer interval (600s) -> 1000ms aligned cadence; medium (60s) -> 500ms; short (10s) -> 250ms.
        assert_eq!(next_progress_tick_ms(false, 1_000, 1_600, 1_000_250), Some(750));
        assert_eq!(next_progress_tick_ms(false, 1_000, 1_060, 1_010_000), Some(500));
        assert_eq!(next_progress_tick_ms(false, 1_000, 1_010, 1_000_000), Some(250));
        assert_eq!(next_progress_tick_ms(false, 1_000, 1_010, 1_009_900), Some(100));
        assert_eq!(next_progress_tick_ms(false, 1_000, 1_010, 1_010_000), None);

        let timer_node = {
            let mut tx = store.tx();
            let t = tx.create();
            tx.set_children(NodeId::ROOT, &[det_node, t]);
            ProgressValue {
                timer_start_s: 1_000,
                timer_end_s: 1_010,
                ..Default::default()
            }.write(&mut tx, t);
            tx.commit_into(&mut changes);
            t
        };

        // Warm one tick.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 500), TickDemand::AfterMs(250));
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&timer_node));
        }

        // Steady-state active timer ticks allocate 0 bytes.
        let (_, allocs) = nativeview_test_support::count_allocs(|| {
            for step in 3u64..15 {
                let mut tx = store.tx();
                let d = hook.tick(&mut tx, 0.016, step * 250);
                assert_eq!(d, TickDemand::AfterMs(250));
                tx.commit_into(&mut changes);
            }
        });
        assert_eq!(allocs, 0, "ProgressTickHook steady-state tick must allocate 0 bytes");

        // Reaching timer_end_s (now_ms=10_000) dirties final completion frame and returns Idle.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 10_000), TickDemand::Idle);
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&timer_node));
        }
        // Subsequent tick stays Idle with zero dirty writes.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 11_000), TickDemand::Idle);
            tx.commit_into(&mut changes);
            assert!(changes.is_empty());
        }
    }
}
