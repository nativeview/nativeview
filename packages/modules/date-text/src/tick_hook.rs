//! Zero-allocation [`FrameTickHook`] for live [`DateText`] (`nv.date_text`) countdowns, timers,
//! and relative timestamps.
//!
//! Computes the exact millisecond delay until the earliest displayed boundary across every live
//! [`DateText`] row in `NodeStore`, returns [`TickDemand::Idle`] when no time-varying rows exist
//! or every bounded countdown has expired, and marks only rows whose formatted output actually
//! changed paint-dirty without mutating their authored words.

use nativeview_engine::{FrameTickHook, TickDemand, WallClock};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};

use crate::{DateText, DateTextMode, StackTextBuf};

/// Computes the exact millisecond delay until the formatted string of one [`DateText`] row next
/// changes at `wall_ms` (Unix epoch milliseconds), or `None` when static/expired/inverted.
#[inline]
pub fn next_date_text_change_ms(
    start_epoch_s: i64,
    target_epoch_s: i64,
    mode: DateTextMode,
    fallback_empty: bool,
    wall_ms: i64,
) -> Option<u32> {
    let now_s = wall_ms.div_euclid(1_000);
    let sub_ms = wall_ms.rem_euclid(1_000) as u32;
    let ms_to_next_sec = 1_000 - sub_ms;

    let secs_until: u128 = match mode {
        DateTextMode::Time | DateTextMode::Date => return None,
        DateTextMode::Timer => {
            if target_epoch_s != 0 {
                1
            } else if start_epoch_s != 0 {
                if now_s < start_epoch_s {
                    // Output stays `0:00` until `now_s == start_epoch_s + 1`.
                    (i128::from(start_epoch_s) - i128::from(now_s) + 1) as u128
                } else {
                    1
                }
            } else {
                return None;
            }
        }
        DateTextMode::BoundedCountdown => {
            if target_epoch_s == 0 && start_epoch_s == 0 {
                return None;
            }
            if now_s >= target_epoch_s || (start_epoch_s != 0 && start_epoch_s >= target_epoch_s) {
                return None;
            }
            if start_epoch_s != 0 && now_s < start_epoch_s {
                // Clamped to `target - start` until `now_s == start_epoch_s + 1` (or `target` if sooner).
                let start_step = i128::from(start_epoch_s) + 1;
                let first_change_s = start_step.min(i128::from(target_epoch_s));
                (first_change_s - i128::from(now_s)).max(1) as u128
            } else {
                1
            }
        }
        DateTextMode::Relative | DateTextMode::Offset => {
            if target_epoch_s == 0 && !fallback_empty {
                return None;
            }
            let diff = i128::from(target_epoch_s) - i128::from(now_s);
            if diff > 0 {
                let delta = diff as u128;
                if delta <= 3_600 {
                    1
                } else if delta <= 86_400 {
                    (delta % 60) + 1
                } else {
                    (delta % 3_600) + 1
                }
            } else {
                let delta = diff.unsigned_abs();
                if delta < 3_600 {
                    1
                } else if delta < 86_400 {
                    60 - (delta % 60)
                } else {
                    3_600 - (delta % 3_600)
                }
            }
        }
    };

    if secs_until == 1 {
        return Some(ms_to_next_sec);
    }
    let total_ms = secs_until
        .saturating_mul(1_000)
        .saturating_sub(u128::from(sub_ms));
    let clamped = total_ms.clamp(1, u128::from(u32::MAX)) as u32;
    Some(clamped)
}

/// Production [`FrameTickHook`] for [`DateText`] (`nv.date_text`) rows.
///
/// Register at [`nativeview_engine::TickPriority::TIMER`] so time-varying countdowns and timers
/// wake only on their exact displayed boundary and idle at 0% CPU once expired or absent.
///
/// # Examples
///
/// ```rust
/// use nativeview_date_text::{DateText, DateTextMode, DateTextTickHook};
/// use nativeview_engine::{FrameTickHook, TickDemand};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut changes = ChangeSet::default();
/// {
///     let mut tx = store.tx();
///     let n = tx.create();
///     tx.set_children(NodeId::ROOT, &[n]);
///     tx.edit::<DateText>(n).target_epoch_s(1_060).mode(DateTextMode::Timer);
///     tx.commit_into(&mut changes);
/// }
///
/// let mut hook = DateTextTickHook::with_epoch_offset_ms(1_000_000);
/// let mut tx = store.tx();
/// assert_eq!(hook.tick(&mut tx, 0.016, 250), TickDemand::AfterMs(750));
/// ```
#[derive(Debug, Clone)]
pub struct DateTextTickHook {
    clock: WallClock,
    last_demand: TickDemand,
    last_tick_epoch_s: Option<i64>,
    self_dirty_frame: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for DateTextTickHook {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTextTickHook {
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
            last_tick_epoch_s: None,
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

impl FrameTickHook for DateTextTickHook {
    #[inline]
    fn demand(&self) -> TickDemand {
        self.last_demand
    }

    #[inline]
    fn demand_on_commit(&self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        if self.self_dirty_frame != 0 && changes.frame == self.self_dirty_frame {
            return self.last_demand;
        }
        let has_rows = !store.row_owners::<DateText>().is_empty();
        if !has_rows {
            return if self.last_demand == TickDemand::Idle {
                TickDemand::Idle
            } else {
                TickDemand::NextFrame
            };
        }
        if changes.table(DateText::slot()).is_some() {
            return TickDemand::NextFrame;
        }
        self.last_demand
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, _dt_s: f32, now_ms: u64) -> TickDemand {
        let wall_ms = self.clock.now_epoch_ms(now_ms);
        let now_s = wall_ms.div_euclid(1_000);
        let prev_s = self.last_tick_epoch_s;

        let mut earliest_ms: Option<u32> = None;
        let mut dirtied_any = false;
        let mut prev_buf = StackTextBuf::new();
        let mut cur_buf = StackTextBuf::new();

        let count = tx.store().row_owners::<DateText>().len();
        for i in 0..count {
            let id = tx.store().row_owners::<DateText>()[i];
            let (next_ms, output_changed) = {
                let Some(row) = tx.store().try_row::<DateText>(id) else {
                    continue;
                };
                let next_ms = next_date_text_change_ms(
                    row.start_epoch_s(),
                    row.target_epoch_s(),
                    row.mode(),
                    row.fallback().is_empty(),
                    wall_ms,
                );
                let changed = if let Some(prev) = prev_s
                    && now_s != prev
                    && row.is_time_varying()
                {
                    let a = row.resolve_str(prev, &mut prev_buf);
                    let b = row.resolve_str(now_s, &mut cur_buf);
                    a != b
                } else {
                    false
                };
                (next_ms, changed)
            };

            if let Some(delay) = next_ms {
                earliest_ms = Some(match earliest_ms {
                    Some(cur) => cur.min(delay),
                    None => delay,
                });
            }
            if output_changed {
                tx.mark_table_paint_dirty::<DateText>(id);
                dirtied_any = true;
            }
        }

        self.last_tick_epoch_s = Some(now_s);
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
    use crate::DateTextValue;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn boundary_delay_matches_exact_formatted_text_change_across_all_tiers_and_negative_epochs() {
        let mut cases: Vec<(i64, i64, DateTextMode, &str, i64)> = vec![
            (0, 1060, DateTextMode::Timer, "", 1000),
            (1000, 1060, DateTextMode::BoundedCountdown, "", 1030),
            (1000, 1060, DateTextMode::BoundedCountdown, "", 990),
            (1050, 0, DateTextMode::Timer, "", 1000),
            // Negative epoch alignment.
            (0, -440, DateTextMode::Timer, "", -500),
            (-600, -400, DateTextMode::BoundedCountdown, "", -500),
        ];
        // Exact Relative/Offset tier boundaries (counting down AND counting up).
        for delta in [3_599i64, 3_600, 3_601, 86_399, 86_400, 86_401] {
            for mode in [DateTextMode::Relative, DateTextMode::Offset] {
                cases.push((0, 100_000 + delta, mode, "", 100_000));
                cases.push((0, 100_000 - delta, mode, "", 100_000));
            }
        }
        for (start, target, mode, fb, now_s) in cases {
            let delay_ms = next_date_text_change_ms(start, target, mode, fb.is_empty(), now_s * 1_000)
                .expect("time-varying must have delay");
            assert_eq!(delay_ms % 1_000, 0, "aligned at sub_ms=0 for {mode:?} ({start},{target},{now_s})");
            let secs = i64::from(delay_ms / 1_000);
            let mut base = String::new();
            let mut before = String::new();
            let mut after = String::new();
            DateText::format_into(start, target, mode, fb, now_s, &mut base);
            DateText::format_into(start, target, mode, fb, now_s + secs - 1, &mut before);
            DateText::format_into(start, target, mode, fb, now_s + secs, &mut after);
            assert_eq!(base, before, "must not change early for {mode:?} ({start},{target},{now_s})");
            assert_ne!(base, after, "must change at boundary for {mode:?} ({start},{target},{now_s})");
        }
        // Negative wall_ms sub-second alignment (-500.250s -> 750ms until -500.000s).
        assert_eq!(next_date_text_change_ms(0, -400, DateTextMode::Timer, true, -500_250), Some(250));
        // Inverted BoundedCountdown (start >= target) is strictly None / Idle!
        assert_eq!(next_date_text_change_ms(1_100, 1_000, DateTextMode::BoundedCountdown, true, 900_000), None);
        assert_eq!(next_date_text_change_ms(1_000, 1_000, DateTextMode::BoundedCountdown, true, 900_000), None);
    }

    #[test]
    fn date_text_tick_hook_deadlines_selective_dirty_no_spurious_wake_and_zero_alloc() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        store.tx().commit_into(&mut changes);

        // 1. Empty store -> Idle.
        let mut hook = DateTextTickHook::with_epoch_offset_ms(1_000_000);
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 250), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }
        assert!(changes.is_empty());

        // 2. Static Date row + inverted BoundedCountdown -> Idle, and unrelated commits NEVER wake!
        let (static_node, inverted_node) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            DateTextValue {
                start_epoch_s: 0, target_epoch_s: 1_700_000_000, mode: DateTextMode::Date, fallback: String::new(),
            }.write(&mut tx, a);
            DateTextValue {
                start_epoch_s: 1_200, target_epoch_s: 1_100, mode: DateTextMode::BoundedCountdown, fallback: String::new(),
            }.write(&mut tx, b);
            tx.commit_into(&mut changes);
            (a, b)
        };
        assert_eq!(hook.demand_on_commit(&store, &changes), TickDemand::NextFrame);
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 500), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }
        // Unrelated commit (creating a plain child without touching DateText) must keep demand Idle!
        {
            let mut tx = store.tx();
            let plain = tx.create();
            tx.set_children(NodeId::ROOT, &[static_node, inverted_node, plain]);
            tx.commit_into(&mut changes);
        }
        assert_eq!(
            hook.demand_on_commit(&store, &changes),
            TickDemand::Idle,
            "unrelated commits must never wake static DateText rows"
        );

        // 3. Co-resident 1s Timer + multi-hour Relative + future-start Timer:
        //    ticking at +1s dirties ONLY the 1s Timer, never the coarse Relative or future-start row!
        let (fast_timer, coarse_rel, future_timer) = {
            let mut tx = store.tx();
            let f = tx.create();
            let r = tx.create();
            let u = tx.create();
            tx.set_children(NodeId::ROOT, &[static_node, f, r, u]);
            DateTextValue {
                start_epoch_s: 1_000, target_epoch_s: 1_002, mode: DateTextMode::BoundedCountdown, fallback: "0:00".to_owned(),
            }.write(&mut tx, f);
            DateTextValue {
                start_epoch_s: 0, target_epoch_s: 1_000 - 3_600, mode: DateTextMode::Relative, fallback: String::new(),
            }.write(&mut tx, r);
            DateTextValue {
                start_epoch_s: 1_050, target_epoch_s: 0, mode: DateTextMode::Timer, fallback: String::new(),
            }.write(&mut tx, u);
            tx.commit_into(&mut changes);
            (f, r, u)
        };
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 250), TickDemand::AfterMs(750));
            tx.commit_into(&mut changes);
        }
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 1_000), TickDemand::AfterMs(1_000));
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&fast_timer), "1s countdown must dirty");
            assert!(!changes.touched.contains(&coarse_rel), "coarse multi-hour Relative must NOT dirty at 1s");
            assert!(!changes.touched.contains(&future_timer), "unstarted future Timer must NOT dirty at 1s");
        }
        // Expire countdown at t=1002s -> dirties final 0:00 frame; coarse_rel (58s left) / future_timer (49s left) take over.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 2_000), TickDemand::AfterMs(49_000));
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&fast_timer));
        }

        // 4. CountingAlloc == 0 on active Timer ticks!
        {
            let mut tx = store.tx();
            tx.edit::<DateText>(fast_timer).mode(DateTextMode::Timer);
            tx.commit_into(&mut changes);
        }
        {
            let mut tx = store.tx();
            let _ = hook.tick(&mut tx, 0.016, 4_000);
            tx.commit_into(&mut changes);
        }
        let (_, allocs) = nativeview_test_support::count_allocs(|| {
            for i in 5u64..20 {
                let mut tx = store.tx();
                let d = hook.tick(&mut tx, 0.016, i * 1_000);
                assert_eq!(d, TickDemand::AfterMs(1_000));
                tx.commit_into(&mut changes);
            }
        });
        assert_eq!(allocs, 0, "DateTextTickHook steady-state tick must allocate 0 bytes");
    }
}
