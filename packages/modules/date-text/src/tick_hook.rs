//! Zero-allocation [`FrameTickHook`] for live [`DateText`] (`nv.date_text`) countdowns, timers,
//! and relative timestamps.
//!
//! Computes the exact millisecond delay until the earliest displayed boundary across every live
//! [`DateText`] row in `NodeStore`, returns [`TickDemand::Idle`] when no time-varying rows exist
//! or every bounded countdown has expired, and marks due rows paint-dirty without mutating their
//! authored words.

use nativeview_engine::{FrameTickHook, TickDemand};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};

use crate::{DateText, DateTextMode};

#[derive(Debug, Clone, Copy)]
enum WallClock {
    /// Reads `SystemTime::now()` on native targets (falls back to `now_ms as i64` on `wasm32`).
    System,
    /// Deterministic wall clock anchored at `epoch_ms_at_zero + now_ms`.
    OffsetMs(i64),
}

impl WallClock {
    #[inline]
    fn now_epoch_ms(self, now_ms: u64) -> i64 {
        match self {
            Self::OffsetMs(base) => base.saturating_add(i64::try_from(now_ms).unwrap_or(i64::MAX)),
            Self::System => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = now_ms;
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
                }
                #[cfg(target_arch = "wasm32")]
                {
                    i64::try_from(now_ms).unwrap_or(i64::MAX)
                }
            }
        }
    }
}

/// Computes the exact millisecond delay until the formatted string of one [`DateText`] row next
/// changes at `wall_ms` (Unix epoch milliseconds), or `None` when static/expired.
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
            if now_s >= target_epoch_s {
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
#[derive(Debug, Clone)]
pub struct DateTextTickHook {
    clock: WallClock,
    last_demand: TickDemand,
    last_tick_epoch_s: Option<i64>,
    self_dirty_frame: u64,
}

impl Default for DateTextTickHook {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTextTickHook {
    /// Creates a hook using the system wall clock on native targets.
    #[inline]
    pub const fn new() -> Self {
        Self {
            clock: WallClock::System,
            last_demand: TickDemand::NextFrame,
            last_tick_epoch_s: None,
            self_dirty_frame: 0,
        }
    }

    /// Creates a deterministic hook where monotonic `now_ms` maps to
    /// `epoch_ms_at_zero + now_ms` (ideal for tests and `wasm32`).
    #[inline]
    pub const fn with_epoch_offset_ms(epoch_ms_at_zero: i64) -> Self {
        Self {
            clock: WallClock::OffsetMs(epoch_ms_at_zero),
            last_demand: TickDemand::NextFrame,
            last_tick_epoch_s: None,
            self_dirty_frame: 0,
        }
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
        if self.last_demand == TickDemand::Idle
            || changes.tables.iter().any(|t| t.slot == DateText::slot())
        {
            return TickDemand::NextFrame;
        }
        self.last_demand
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, _dt_s: f32, now_ms: u64) -> TickDemand {
        let wall_ms = self.clock.now_epoch_ms(now_ms);
        let now_s = wall_ms.div_euclid(1_000);
        let prev_s = self.last_tick_epoch_s;
        let second_advanced = prev_s.is_some_and(|p| now_s != p);

        let mut earliest_ms: Option<u32> = None;
        let mut dirtied_any = false;
        let count = tx.store().row_owners::<DateText>().len();
        for i in 0..count {
            let id = tx.store().row_owners::<DateText>()[i];
            let Some(row) = tx.store().try_row::<DateText>(id) else {
                continue;
            };
            let mode = row.mode();
            let start_s = row.start_epoch_s();
            let target_s = row.target_epoch_s();
            let fb_empty = row.fallback().is_empty();
            let time_varying = row.is_time_varying();

            let next_ms = next_date_text_change_ms(start_s, target_s, mode, fb_empty, wall_ms);
            if let Some(delay) = next_ms {
                earliest_ms = Some(match earliest_ms {
                    Some(cur) => cur.min(delay),
                    None => delay,
                });
            }

            if second_advanced && time_varying {
                let should_dirty = match mode {
                    DateTextMode::BoundedCountdown => {
                        // Repaint while counting down AND on the exact final tick crossing `target`.
                        prev_s.is_some_and(|p| p < target_s)
                    }
                    _ => next_ms.is_some(),
                };
                if should_dirty {
                    tx.mark_table_paint_dirty::<DateText>(id);
                    dirtied_any = true;
                }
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
    use crate::DateTextRow;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn boundary_delay_matches_exact_formatted_text_change() {
        // Verify for every live mode that text at `now_s + secs - 1` equals `now_s` and
        // text at `now_s + secs` differs!
        let cases = [
            (0, 1060, DateTextMode::Timer, "", 1000),
            (1000, 1060, DateTextMode::BoundedCountdown, "", 1030),
            (1000, 1060, DateTextMode::BoundedCountdown, "", 990),
            (0, 1045, DateTextMode::Relative, "", 1000),
            (0, 1000 + 7259, DateTextMode::Relative, "", 1000),
            (0, 1000 - 3600, DateTextMode::Offset, "", 1000),
            (0, 1000 + 86_405, DateTextMode::Relative, "", 1000),
        ];
        for (start, target, mode, fb, now_s) in cases {
            let delay_ms = next_date_text_change_ms(start, target, mode, fb.is_empty(), now_s * 1_000)
                .expect("time-varying must have delay");
            assert_eq!(delay_ms % 1_000, 0, "aligned at sub_ms=0");
            let secs = i64::from(delay_ms / 1_000);
            let mut base = String::new();
            let mut before = String::new();
            let mut after = String::new();
            DateText::format_into(start, target, mode, fb, now_s, &mut base);
            DateText::format_into(start, target, mode, fb, now_s + secs - 1, &mut before);
            DateText::format_into(start, target, mode, fb, now_s + secs, &mut after);
            assert_eq!(base, before, "must not change early for {mode:?} at {now_s}");
            assert_ne!(base, after, "must change at exact boundary for {mode:?} at {now_s}");
        }
    }

    #[test]
    fn date_text_tick_hook_deadlines_expiry_and_zero_alloc() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();

        // Flush initial ROOT creation commit.
        store.tx().commit_into(&mut changes);

        // 1. Empty store -> Idle, 0 allocs.
        let mut hook = DateTextTickHook::with_epoch_offset_ms(1_000_000);
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 250), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }
        assert!(changes.is_empty());

        // 2. Static Date / Time nodes -> Idle.
        let static_node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            DateTextRow::write(
                &mut tx,
                n,
                &DateTextRow {
                    start_epoch_s: 0,
                    target_epoch_s: 1_700_000_000,
                    mode: DateTextMode::Date,
                    fallback: String::new(),
                },
            );
            tx.commit_into(&mut changes);
            n
        };
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 500), TickDemand::Idle);
            tx.commit_into(&mut changes);
        }

        // 3. Relative >= 1h away -> aligned minute boundary (up to 60_000 ms).
        let rel_node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[static_node, n]);
            DateTextRow::write(
                &mut tx,
                n,
                &DateTextRow {
                    start_epoch_s: 0,
                    target_epoch_s: 1_000 - 3_600,
                    mode: DateTextMode::Relative,
                    fallback: String::new(),
                },
            );
            tx.commit_into(&mut changes);
            n
        };
        {
            let mut tx = store.tx();
            // wall_ms = 1_000_000 + 0 = 1000.000s -> delta = 3600s counting up -> 60_000ms.
            assert_eq!(hook.tick(&mut tx, 0.016, 0), TickDemand::AfterMs(60_000));
            tx.commit_into(&mut changes);
        }

        // 4. Add a BoundedCountdown expiring in 2 seconds -> dominates with <= 1000ms aligned to second boundary!
        let countdown = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[static_node, n]);
            tx.remove(rel_node);
            DateTextRow::write(
                &mut tx,
                n,
                &DateTextRow {
                    start_epoch_s: 1_000,
                    target_epoch_s: 1_002,
                    mode: DateTextMode::BoundedCountdown,
                    fallback: "0:00".to_owned(),
                },
            );
            tx.commit_into(&mut changes);
            n
        };
        // At sub_ms=250 -> 750ms until next second boundary.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 250), TickDemand::AfterMs(750));
            tx.commit_into(&mut changes);
        }
        // Advance to t=1001.000s (now_ms=1000): dirties countdown for repaint, demands AfterMs(1000).
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 1_000), TickDemand::AfterMs(1_000));
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&countdown));
        }
        // Advance to t=1002.000s (now_ms=2000): expires! Dirties final 0:00 frame and demands Idle!
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 2_000), TickDemand::Idle);
            tx.commit_into(&mut changes);
            assert!(changes.touched.contains(&countdown));
        }
        // Subsequent tick at t=1003.000s stays Idle with zero dirty writes.
        {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 0.016, 3_000), TickDemand::Idle);
            tx.commit_into(&mut changes);
            assert!(changes.is_empty());
        }

        // 5. CountingAlloc == 0 on active Timer ticks!
        {
            let mut tx = store.tx();
            tx.edit::<DateText>(countdown).mode(DateTextMode::Timer);
            tx.commit_into(&mut changes);
        }
        // Warm buffers once.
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
