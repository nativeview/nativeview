use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
};
use nativeview_store::{NodeStore, Transaction};

use super::*;

nativeview_test_support::install_counting_allocator!();

struct CountingHook {
    remaining: Arc<AtomicU32>,
    ticks: Arc<AtomicU32>,
}

impl FrameTickHook for CountingHook {
    fn demand(&self) -> TickDemand {
        if self.remaining.load(Ordering::Relaxed) > 0 {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        let cur = self.remaining.load(Ordering::Relaxed);
        if cur > 0 {
            self.remaining.store(cur - 1, Ordering::Relaxed);
        }
        self.demand()
    }
}

struct RepeatingTimerHook {
    interval_ms: u32,
    ticks: Arc<AtomicU32>,
    max_ticks: u32,
    tag: &'static str,
    log: Option<Arc<Mutex<Vec<&'static str>>>>,
}

impl FrameTickHook for RepeatingTimerHook {
    fn demand(&self) -> TickDemand {
        if self.ticks.load(Ordering::Relaxed) < self.max_ticks {
            TickDemand::AfterMs(self.interval_ms)
        } else {
            TickDemand::Idle
        }
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        let prev = self.ticks.fetch_add(1, Ordering::Relaxed);
        if let Some(ref log) = self.log {
            log.lock().expect("log").push(self.tag);
        }
        if prev + 1 < self.max_ticks {
            TickDemand::AfterMs(self.interval_ms)
        } else {
            TickDemand::Idle
        }
    }
}

struct RecordingHook {
    tag: &'static str,
    next: TickDemand,
    log: Arc<Mutex<Vec<&'static str>>>,
}

impl FrameTickHook for RecordingHook {
    fn demand(&self) -> TickDemand {
        self.next
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.log.lock().expect("log").push(self.tag);
        self.next
    }
}

#[test]
fn tick_demand_merge_normalize_and_abi_roundtrip() {
    assert_eq!(TickDemand::AfterMs(0).normalize(), TickDemand::NextFrame);
    assert_eq!(TickDemand::Idle.merge(TickDemand::Idle), TickDemand::Idle);
    assert_eq!(TickDemand::Idle.merge(TickDemand::AfterMs(500)), TickDemand::AfterMs(500));
    assert_eq!(TickDemand::AfterMs(500).merge(TickDemand::Idle), TickDemand::AfterMs(500));
    assert_eq!(TickDemand::AfterMs(500).merge(TickDemand::AfterMs(200)), TickDemand::AfterMs(200));
    assert_eq!(TickDemand::AfterMs(500).merge(TickDemand::AfterMs(0)), TickDemand::NextFrame);
    assert_eq!(TickDemand::AfterMs(500).merge(TickDemand::NextFrame), TickDemand::NextFrame);
    assert_eq!(TickDemand::NextFrame.merge(TickDemand::AfterMs(10)), TickDemand::NextFrame);

    assert_eq!(TickDemand::Idle.to_abi(), (NV_TICK_DEMAND_IDLE, 0));
    assert_eq!(TickDemand::NextFrame.to_abi(), (NV_TICK_DEMAND_NEXT_FRAME, 0));
    assert_eq!(TickDemand::AfterMs(0).to_abi(), (NV_TICK_DEMAND_NEXT_FRAME, 0));
    assert_eq!(TickDemand::AfterMs(750).to_abi(), (NV_TICK_DEMAND_AFTER_MS, 750));
    let outcome = |demand, next_tick_ms| nativeview_abi::NvTickOutcome {
        changed: 0,
        demand,
        next_tick_ms,
        flags: 0,
    };
    assert_eq!(TickDemand::from_outcome(outcome(NV_TICK_DEMAND_IDLE, 99)), Some(TickDemand::Idle));
    assert_eq!(TickDemand::from_outcome(outcome(NV_TICK_DEMAND_NEXT_FRAME, 0)), Some(TickDemand::NextFrame));
    assert_eq!(TickDemand::from_outcome(outcome(NV_TICK_DEMAND_AFTER_MS, 0)), Some(TickDemand::NextFrame));
    assert_eq!(TickDemand::from_outcome(outcome(NV_TICK_DEMAND_AFTER_MS, 750)), Some(TickDemand::AfterMs(750)));
    assert_eq!(TickDemand::from_outcome(outcome(99, 0)), None);
}

#[test]
fn clamp_dt_s_handles_edge_cases() {
    assert_eq!(clamp_dt_s(f32::NAN), 0.0);
    assert_eq!(clamp_dt_s(f32::INFINITY), 0.0);
    assert_eq!(clamp_dt_s(f32::NEG_INFINITY), 0.0);
    assert_eq!(clamp_dt_s(-0.0), 0.0);
    assert_eq!(clamp_dt_s(-1.0), 0.0);
    assert_eq!(clamp_dt_s(0.016), 0.016);
    assert_eq!(clamp_dt_s(1.5), MAX_DT_S);
}

#[test]
fn frame_clock_clamps_and_handles_non_finite() {
    let mut clock = FrameClock::new();
    assert_eq!(clock.step_at(false, 1.0), None);
    assert_eq!(clock.step_at(true, 1.0), Some(0.0));
    assert_eq!(clock.step_at(true, f64::NAN), Some(0.0));
    assert!((clock.step_at(true, 1.016).unwrap() - 0.016).abs() < 1e-5);
    assert_eq!(clock.step_at(true, 1e300), Some(MAX_DT_S));
    assert_eq!(clock.step_at(false, 5.1), None);
    assert_eq!(clock.step_at(true, 5.2), Some(0.0));

    #[cfg(not(target_arch = "wasm32"))]
    {
        assert_eq!(clock.step(false), None);
        assert_eq!(clock.step(true), Some(0.0));
        let dt = clock.step(true).unwrap();
        assert!((0.0..=MAX_DT_S).contains(&dt));
    }
}

#[test]
fn registry_priority_order_stable_slots_and_remove() {
    let mut store = NodeStore::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut reg = FrameTickRegistry::new();

    let (id_timer, slot_timer, _) = reg.push_with_priority(
        TickPriority::TIMER,
        Box::new(RecordingHook {
            tag: "timer",
            next: TickDemand::Idle,
            log: Arc::clone(&log),
        }),
    );
    let (id_motion, slot_motion, _) = reg.push_with_priority(
        TickPriority::MOTION,
        Box::new(RecordingHook {
            tag: "motion",
            next: TickDemand::NextFrame,
            log: Arc::clone(&log),
        }),
    );
    let (id_input, slot_input, _) = reg.push_with_priority(
        TickPriority::INPUT,
        Box::new(RecordingHook {
            tag: "input",
            next: TickDemand::NextFrame,
            log: Arc::clone(&log),
        }),
    );
    let (_id_normal, slot_normal, _) = reg.push_with_priority(
        TickPriority::NORMAL,
        Box::new(RecordingHook {
            tag: "normal",
            next: TickDemand::NextFrame,
            log: Arc::clone(&log),
        }),
    );

    // Slot indices are strictly stable regardless of priority insertion order.
    assert_eq!((slot_timer, slot_motion, slot_input, slot_normal), (0, 1, 2, 3));
    let timer_waker = reg.slot_waker(slot_timer);
    let motion_waker = reg.slot_waker(slot_motion);

    // Wake timer slot manually and tick: execution order must be input -> normal -> motion -> timer.
    timer_waker.wake();
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 100);
        assert_eq!(d, TickDemand::NextFrame);
    }
    assert_eq!(*log.lock().unwrap(), vec!["input", "normal", "motion", "timer"]);

    // Removing id_input (slot 2) must NOT invalidate slot_motion (1) or slot_normal (3).
    assert!(reg.remove(id_input));
    assert!(!reg.remove(id_input));
    assert_eq!(reg.len(), 3);
    log.lock().unwrap().clear();
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 116);
        assert_eq!(d, TickDemand::NextFrame);
    }
    assert_eq!(*log.lock().unwrap(), vec!["normal", "motion"]);

    // Removing id_motion makes its SlotWaker a safe no-op (never wakes other slots or spins).
    assert!(reg.remove(id_motion));
    assert!(reg.remove(id_timer));
    motion_waker.wake();
    assert!(!reg.has_pending_wakes());
}

#[test]
fn deadlines_aggregate_across_non_due_hooks_and_skip_when_future() {
    let mut store = NodeStore::new();
    let mut reg = FrameTickRegistry::new();

    let ticks_fast = Arc::new(AtomicU32::new(0));
    let ticks_slow = Arc::new(AtomicU32::new(0));
    let (_id_fast, _s0, d0) = reg.push_with_priority(
        TickPriority::TIMER,
        Box::new(RepeatingTimerHook {
            interval_ms: 200,
            ticks: Arc::clone(&ticks_fast),
            max_ticks: 1,
            tag: "fast",
            log: None,
        }),
    );
    let (_id_slow, _s1, d1) = reg.push_with_priority(
        TickPriority::TIMER,
        Box::new(RepeatingTimerHook {
            interval_ms: 500,
            ticks: Arc::clone(&ticks_slow),
            max_ticks: 2,
            tag: "slow",
            log: None,
        }),
    );
    assert_eq!(d0, TickDemand::AfterMs(200));
    assert_eq!(d1, TickDemand::AfterMs(500));

    // At t=100, neither is due; earliest deadline is 200 -> AfterMs(100).
    assert!(!reg.has_due(100));
    assert_eq!(reg.next_demand(100), TickDemand::AfterMs(100));

    // At t=200, fast fires and transitions to Idle, while slow is still waiting until t=500 -> AfterMs(300)!
    assert!(reg.has_due(200));
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 200);
        assert_eq!(d, TickDemand::AfterMs(300));
    }
    assert_eq!(ticks_fast.load(Ordering::Relaxed), 1);
    assert_eq!(ticks_slow.load(Ordering::Relaxed), 0);

    // At t=500, slow fires and schedules t=1000.
    assert!(reg.has_due(500));
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 500);
        assert_eq!(d, TickDemand::AfterMs(500));
    }
    assert_eq!(ticks_slow.load(Ordering::Relaxed), 1);

    // At t=1000, slow finishes and transitions to Idle -> aggregate demand is Idle.
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 1000);
        assert_eq!(d, TickDemand::Idle);
    }
    assert_eq!(ticks_slow.load(Ordering::Relaxed), 2);
    assert!(!reg.has_due(2000));
    assert_eq!(reg.next_demand(2000), TickDemand::Idle);
}

#[test]
fn overflow_slots_support_deadlines_and_wakers() {
    let mut store = NodeStore::new();
    let mut reg = FrameTickRegistry::new();
    let low_ticks = Arc::new(AtomicU32::new(0));
    for _ in 0..64 {
        reg.push(Box::new(CountingHook {
            remaining: Arc::new(AtomicU32::new(0)),
            ticks: Arc::clone(&low_ticks),
        }));
    }
    let ov_ticks = Arc::new(AtomicU32::new(0));
    let (id, slot, demand) = reg.push(Box::new(RepeatingTimerHook {
        interval_ms: 300,
        ticks: Arc::clone(&ov_ticks),
        max_ticks: 2,
        tag: "ov",
        log: None,
    }));
    assert_eq!(slot, 64);
    assert_eq!(demand, TickDemand::AfterMs(300));
    assert!(!reg.has_due(100));
    assert_eq!(reg.next_demand(100), TickDemand::AfterMs(200));

    // Waking overflow slot does NOT wake low slots 0..64.
    reg.slot_waker(slot).wake();
    assert!(reg.has_due(100));
    {
        let mut tx = store.tx();
        let d = reg.tick_active(&mut tx, 0.016, 100);
        assert_eq!(d, TickDemand::AfterMs(300));
    }
    assert_eq!(ov_ticks.load(Ordering::Relaxed), 1);
    assert_eq!(low_ticks.load(Ordering::Relaxed), 0);
    assert!(reg.remove(id));
    assert_eq!(reg.next_demand(500), TickDemand::Idle);
}

#[test]
fn warm_idle_deadline_wake_and_tick_active_are_zero_alloc() {
    let mut store = NodeStore::new();
    let woke_calls = Arc::new(AtomicU32::new(0));
    let woke_cb = Arc::clone(&woke_calls);
    let mut reg = FrameTickRegistry::with_on_wake(Arc::new(move || {
        woke_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let active_rem = Arc::new(AtomicU32::new(100));
    let active_ticks = Arc::new(AtomicU32::new(0));
    let (_, slot_active, _) = reg.push_with_priority(
        TickPriority::MOTION,
        Box::new(CountingHook {
            remaining: Arc::clone(&active_rem),
            ticks: Arc::clone(&active_ticks),
        }),
    );
    let timer_ticks = Arc::new(AtomicU32::new(0));
    reg.push_with_priority(
        TickPriority::TIMER,
        Box::new(RepeatingTimerHook {
            interval_ms: 500,
            ticks: Arc::clone(&timer_ticks),
            max_ticks: 100,
            tag: "t",
            log: None,
        }),
    );
    let slot_waker = reg.slot_waker(slot_active);

    // Warm one tick.
    {
        let mut tx = store.tx();
        let _ = reg.tick_active(&mut tx, 0.016, 1000);
    }

    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for i in 1u64..=32 {
            let now = 1000 + i * 16;
            slot_waker.wake();
            assert!(reg.has_due(now));
            let mut tx = store.tx();
            let d = reg.tick_active(&mut tx, 0.016, now);
            assert_eq!(d, TickDemand::NextFrame);
        }
        // Timer fired at 1512 -> next deadline is 2012; settling active hook at 1600 leaves AfterMs(412).
        active_rem.store(0, Ordering::Relaxed);
        {
            let mut tx = store.tx();
            let d = reg.tick_active(&mut tx, 0.016, 1600);
            assert_eq!(d, TickDemand::AfterMs(412));
        }
        for i in 1u64..=32 {
            let now = 1600 + i * 10;
            assert!(!reg.has_due(now));
            assert_eq!(reg.next_demand(now), TickDemand::AfterMs((2012 - now) as u32));
        }
    });
    assert_eq!(allocs, 0, "steady-state wake/has_due/next_demand/tick_active must be 0-alloc");
    assert_eq!(woke_calls.load(Ordering::Relaxed), 32);
}

#[test]
fn u64_max_idle_and_saturated_deadline_never_collide() {
    let mut store = NodeStore::new();
    let mut reg = FrameTickRegistry::new();
    let idle_ticks = Arc::new(AtomicU32::new(0));
    reg.push(Box::new(CountingHook {
        remaining: Arc::new(AtomicU32::new(0)),
        ticks: Arc::clone(&idle_ticks),
    }));

    // Idle hook at now_ms == u64::MAX must NEVER look due or report NextFrame.
    assert!(!reg.has_due(u64::MAX));
    assert_eq!(reg.next_demand(u64::MAX), TickDemand::Idle);
    {
        let mut tx = store.tx();
        assert_eq!(reg.tick_active(&mut tx, 0.016, u64::MAX), TickDemand::Idle);
    }
    assert_eq!(idle_ticks.load(Ordering::Relaxed), 0);

    // Saturated deadline: now_ms = u64::MAX - 10 with AfterMs(500) saturates deadline to u64::MAX.
    let timer_ticks = Arc::new(AtomicU32::new(0));
    let mut reg2 = FrameTickRegistry::new();
    let (_, slot, _) = reg2.push(Box::new(RepeatingTimerHook {
        interval_ms: 500,
        ticks: Arc::clone(&timer_ticks),
        max_ticks: 2,
        tag: "sat",
        log: None,
    }));
    reg2.slot_waker(slot).wake();
    {
        let mut tx = store.tx();
        let d = reg2.tick_active(&mut tx, 0.016, u64::MAX - 10);
        // Deadline saturated at u64::MAX -> remaining is 10ms, NOT Idle!
        assert_eq!(d, TickDemand::AfterMs(10));
    }
    assert_eq!(timer_ticks.load(Ordering::Relaxed), 1);
    assert!(!reg2.has_due(u64::MAX - 5));
    assert_eq!(reg2.next_demand(u64::MAX - 5), TickDemand::AfterMs(5));
    assert!(reg2.has_due(u64::MAX));
    assert_eq!(reg2.next_demand(u64::MAX), TickDemand::NextFrame);
    {
        let mut tx = store.tx();
        assert_eq!(reg2.tick_active(&mut tx, 0.016, u64::MAX), TickDemand::Idle);
    }
    assert_eq!(timer_ticks.load(Ordering::Relaxed), 2);
}

#[test]
fn refresh_active_never_starves_deadlines_and_handles_backward_now_ms() {
    let mut store = NodeStore::new();
    let mut reg = FrameTickRegistry::new();
    let ticks = Arc::new(AtomicU32::new(0));
    reg.push(Box::new(RepeatingTimerHook {
        interval_ms: 1_000,
        ticks: Arc::clone(&ticks),
        max_ticks: 5,
        tag: "t",
        log: None,
    }));

    // Initial deadline is 1000 (base 0 + 1000).
    assert_eq!(reg.next_demand(0), TickDemand::AfterMs(1_000));
    // Repeated unrelated refresh_active calls at t=500 and t=900 must NOT push deadline past 1000.
    reg.refresh_active(500);
    assert_eq!(reg.next_demand(500), TickDemand::AfterMs(500));
    reg.refresh_active(900);
    assert_eq!(reg.next_demand(900), TickDemand::AfterMs(100));
    // Backward now_ms must not underflow or panic; deadline remains 1000.
    assert!(!reg.has_due(200));
    assert_eq!(reg.next_demand(200), TickDemand::AfterMs(800));
    // Fires cleanly on schedule at t=1000.
    assert!(reg.has_due(1_000));
    {
        let mut tx = store.tx();
        assert_eq!(reg.tick_active(&mut tx, 0.016, 1_000), TickDemand::AfterMs(1_000));
    }
    assert_eq!(ticks.load(Ordering::Relaxed), 1);
}

#[test]
fn removing_last_overflow_slot_clears_stale_woken_overflow_for_future_slots() {
    let mut store = NodeStore::new();
    let mut reg = FrameTickRegistry::new();
    for _ in 0..64 {
        reg.push(Box::new(CountingHook {
            remaining: Arc::new(AtomicU32::new(0)),
            ticks: Arc::new(AtomicU32::new(0)),
        }));
    }
    let (id64, slot64, _) = reg.push(Box::new(CountingHook {
        remaining: Arc::new(AtomicU32::new(0)),
        ticks: Arc::new(AtomicU32::new(0)),
    }));
    assert_eq!(slot64, 64);

    // Wake overflow slot 64, then remove it BEFORE draining wakes.
    reg.slot_waker(slot64).wake();
    assert!(reg.remove(id64));

    // Push a brand-new Idle overflow slot 65: it must NOT inherit the stale overflow wake!
    let ticks65 = Arc::new(AtomicU32::new(0));
    let (_id65, slot65, demand65) = reg.push(Box::new(CountingHook {
        remaining: Arc::new(AtomicU32::new(0)),
        ticks: Arc::clone(&ticks65),
    }));
    assert_eq!(slot65, 65);
    assert_eq!(demand65, TickDemand::Idle);
    assert!(!reg.has_pending_wakes());
    assert!(!reg.has_due(100));
    assert_eq!(reg.next_demand(100), TickDemand::Idle);
    {
        let mut tx = store.tx();
        assert_eq!(reg.tick_active(&mut tx, 0.016, 100), TickDemand::Idle);
    }
    assert_eq!(ticks65.load(Ordering::Relaxed), 0);
}

/// A hook that ticks once per wake of the [`SlotWaker`] the registry handed it.
struct WakeOnlyHook {
    waker: Arc<Mutex<Option<SlotWaker>>>,
    ticks: Arc<AtomicU32>,
}

impl FrameTickHook for WakeOnlyHook {
    fn demand(&self) -> TickDemand {
        TickDemand::Idle
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        TickDemand::Idle
    }

    fn bind_waker(&mut self, waker: SlotWaker) {
        *self.waker.lock().expect("waker") = Some(waker);
    }
}

/// Every registration path (`from_entries_with_on_wake`, used for `RuntimeBuilder::tick_hook*`,
/// and `push*`) binds the hook's own slot waker, which schedules exactly that hook.
#[test]
fn every_registration_path_binds_the_hooks_slot_waker() {
    let on_wake_calls = Arc::new(AtomicU32::new(0));
    let calls = Arc::clone(&on_wake_calls);
    let hook = |ticks: &Arc<AtomicU32>| {
        let waker = Arc::new(Mutex::new(None));
        (Box::new(WakeOnlyHook { waker: Arc::clone(&waker), ticks: Arc::clone(ticks) }), waker)
    };
    let (built_ticks, pushed_ticks) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (built, built_waker) = hook(&built_ticks);
    let mut reg = FrameTickRegistry::from_entries_with_on_wake(
        vec![(TickPriority::MOTION, built as Box<dyn FrameTickHook>)],
        Arc::new(move || {
            calls.fetch_add(1, Ordering::Relaxed);
        }),
    );
    let (pushed, pushed_waker) = hook(&pushed_ticks);
    let (_, pushed_slot, _) = reg.push(pushed);
    let slot_of = |w: &Arc<Mutex<Option<SlotWaker>>>| w.lock().expect("waker").as_ref().expect("bound at registration").slot();
    assert_eq!((slot_of(&built_waker), slot_of(&pushed_waker)), (0, pushed_slot));

    let mut store = NodeStore::new();
    let mut tick = |now_ms: u64| {
        let mut tx = store.tx();
        let _ = reg.tick_active(&mut tx, 0.016, now_ms);
    };
    tick(16);
    assert_eq!((built_ticks.load(Ordering::Relaxed), pushed_ticks.load(Ordering::Relaxed)), (0, 0), "idle hooks never tick");
    built_waker.lock().expect("waker").as_ref().expect("bound").wake();
    assert_eq!(on_wake_calls.load(Ordering::Relaxed), 1, "the host wake callback fired");
    tick(32);
    assert_eq!((built_ticks.load(Ordering::Relaxed), pushed_ticks.load(Ordering::Relaxed)), (1, 0), "only the woken hook ticks");
    pushed_waker.lock().expect("waker").as_ref().expect("bound").wake();
    tick(48);
    assert_eq!((built_ticks.load(Ordering::Relaxed), pushed_ticks.load(Ordering::Relaxed)), (1, 1));
}

struct StickyEnvHook {
    rm_calls: Arc<AtomicU32>,
    last_rm: Arc<std::sync::atomic::AtomicBool>,
    caps_calls: Arc<AtomicU32>,
    last_caps: Arc<AtomicU32>,
    wake_on_env: bool,
}

impl FrameTickHook for StickyEnvHook {
    fn demand(&self) -> TickDemand { TickDemand::Idle }
    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand { TickDemand::Idle }
    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        self.rm_calls.fetch_add(1, Ordering::Relaxed);
        self.last_rm.store(reduced, Ordering::Relaxed);
        if self.wake_on_env { TickDemand::NextFrame } else { TickDemand::Idle }
    }
    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        self.caps_calls.fetch_add(1, Ordering::Relaxed);
        self.last_caps.store(caps, Ordering::Relaxed);
        if self.wake_on_env { TickDemand::NextFrame } else { TickDemand::Idle }
    }
}

#[test]
fn sticky_reduced_motion_and_caps_seed_live_late_overflow_and_allocate_zero() {
    use std::sync::atomic::AtomicBool;
    let probe = |wake_on_env: bool| {
        let (rc, lr, cc, lc) = (
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicU32::new(0)),
        );
        let h = Box::new(StickyEnvHook {
            rm_calls: Arc::clone(&rc), last_rm: Arc::clone(&lr),
            caps_calls: Arc::clone(&cc), last_caps: Arc::clone(&lc), wake_on_env,
        });
        (h, rc, lr, cc, lc)
    };

    // Set before any hook is registered, then push a late hook.
    let mut reg = FrameTickRegistry::new();
    reg.set_reduced_motion(true, 10);
    reg.set_compositor_anim_caps(0b101, 10);
    let (h0, rc0, lr0, cc0, lc0) = probe(true);
    let (_, slot0, d0) = reg.push(h0);
    assert_eq!((slot0, d0), (0, TickDemand::NextFrame));
    assert_eq!((rc0.load(Ordering::Relaxed), lr0.load(Ordering::Relaxed)), (1, true));
    assert_eq!((cc0.load(Ordering::Relaxed), lc0.load(Ordering::Relaxed)), (1, 0b101));

    // Repeat calls are no-ops; changes reach live hooks with 0 heap allocations.
    let ((), allocs) = nativeview_test_support::count_allocs(|| {
        reg.set_reduced_motion(true, 20);
        reg.set_compositor_anim_caps(0b101, 20);
        reg.set_reduced_motion(false, 30);
        reg.set_compositor_anim_caps(0b11, 30);
        reg.set_reduced_motion(true, 40);
    });
    assert_eq!(allocs, 0, "sticky env notifications must allocate 0 bytes");
    assert_eq!((rc0.load(Ordering::Relaxed), lr0.load(Ordering::Relaxed)), (3, true));
    assert_eq!((cc0.load(Ordering::Relaxed), lc0.load(Ordering::Relaxed)), (2, 0b11));

    // Overflow slots (>= 64) are seeded on push and notified on change too.
    for _ in 1..64 {
        reg.push(Box::new(CountingHook { remaining: Arc::new(AtomicU32::new(0)), ticks: Arc::new(AtomicU32::new(0)) }));
    }
    let (h64, rc64, lr64, cc64, lc64) = probe(true);
    let (_, slot64, d64) = reg.push(h64);
    assert_eq!((slot64, d64), (64, TickDemand::NextFrame));
    assert_eq!((rc64.load(Ordering::Relaxed), lr64.load(Ordering::Relaxed)), (1, true));
    assert_eq!((cc64.load(Ordering::Relaxed), lc64.load(Ordering::Relaxed)), (1, 0b11));
    reg.set_reduced_motion(false, 50);
    assert_eq!((rc64.load(Ordering::Relaxed), lr64.load(Ordering::Relaxed)), (2, false));
}
