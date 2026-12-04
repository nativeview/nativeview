//! Unit, zero-allocation (`CountingAlloc`), dead-weak pruning, and re-entrancy tests for
//! [`nativeview_resources::MemoryPressureHub`].

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_resources::{
    MemoryPressureHub, MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant,
    ParticipantId,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

struct CountingParticipant {
    name: &'static str,
    bytes_per_trim: usize,
    entries_per_trim: usize,
    calls: AtomicUsize,
    last_level: Mutex<Option<MemoryPressureLevel>>,
}

impl CountingParticipant {
    fn new(name: &'static str, bytes_per_trim: usize, entries_per_trim: usize) -> Arc<Self> {
        let p = Arc::new(Self {
            name,
            bytes_per_trim,
            entries_per_trim,
            calls: AtomicUsize::new(0),
            last_level: Mutex::new(None),
        });
        drop(p.last_level.lock());
        p
    }
}

impl MemoryTrimParticipant for CountingParticipant {
    fn name(&self) -> &'static str {
        self.name
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.calls.fetch_add(1, Ordering::Relaxed);
        *self.last_level.lock().expect("last_level lock") = Some(level);
        MemoryTrimOutcome {
            bytes_freed: self.bytes_per_trim,
            entries_evicted: self.entries_per_trim,
        }
    }
}

#[test]
fn register_scoped_into_id_and_unregister_semantics() {
    let hub = MemoryPressureHub::new();
    assert!(hub.is_empty());
    assert_eq!(hub.len(), 0);

    let p1 = CountingParticipant::new("p1", 1024, 2);
    let p2 = CountingParticipant::new("p2", 2048, 3);

    {
        let reg1 = hub.register_scoped(Arc::clone(&p1) as Arc<dyn MemoryTrimParticipant>);
        assert_ne!(reg1.id().get(), 0);
        assert_eq!(hub.len(), 1);

        let reg2 = hub.register_scoped(Arc::clone(&p2) as Arc<dyn MemoryTrimParticipant>);
        let id2 = reg2.into_id();
        assert_eq!(hub.len(), 2);

        let report = hub.notify(MemoryPressureLevel::Moderate);
        assert_eq!(report.participants_notified, 2);
        assert_eq!(report.bytes_freed, 3072);
        assert_eq!(report.entries_evicted, 5);
        assert_eq!(p1.calls.load(Ordering::Relaxed), 1);
        assert_eq!(p2.calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            *p1.last_level.lock().expect("last_level lock"),
            Some(MemoryPressureLevel::Moderate)
        );

        // Disarmed reg2 stays registered after leaving inner scope, while reg1 unregisters.
        assert_ne!(id2.get(), 0);
        assert!(hub.unregister(id2));
        assert!(!hub.unregister(id2));
    }

    assert!(hub.is_empty());
    let report = hub.notify(MemoryPressureLevel::Critical);
    assert_eq!(report.participants_notified, 0);
    assert_eq!(report.bytes_freed, 0);
    assert_eq!(report.entries_evicted, 0);
    assert_eq!(p1.calls.load(Ordering::Relaxed), 1);
    assert_eq!(p2.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn weak_participants_are_notified_while_alive_and_pruned_when_dropped() {
    let hub = MemoryPressureHub::new();
    let alive = CountingParticipant::new("alive", 512, 1);
    let transient = CountingParticipant::new("transient", 1024, 4);

    let weak_alive = Arc::downgrade(&alive) as std::sync::Weak<dyn MemoryTrimParticipant>;
    let weak_transient = Arc::downgrade(&transient) as std::sync::Weak<dyn MemoryTrimParticipant>;
    let _id_a = hub.register_weak(weak_alive);
    let _id_t = hub.register_weak(weak_transient);
    assert_eq!(hub.len(), 2);

    let r1 = hub.notify(MemoryPressureLevel::Background);
    assert_eq!(r1.participants_notified, 2);
    assert_eq!(r1.bytes_freed, 1536);
    assert_eq!(r1.entries_evicted, 5);

    drop(transient);
    // Entry is pruned lazily on the next notify.
    let r2 = hub.notify(MemoryPressureLevel::Critical);
    assert_eq!(r2.participants_notified, 1);
    assert_eq!(r2.bytes_freed, 512);
    assert_eq!(r2.entries_evicted, 1);
    assert_eq!(hub.len(), 1);

    drop(alive);
    let r3 = hub.notify(MemoryPressureLevel::Moderate);
    assert_eq!(r3.participants_notified, 0);
    assert_eq!(hub.len(), 0);
    assert!(hub.is_empty());
}

#[test]
fn reentrant_register_and_unregister_inside_trim_memory_never_deadlocks() {
    struct ReentrantParticipant {
        hub: Arc<MemoryPressureHub>,
        self_id: Mutex<Option<ParticipantId>>,
        extra: Arc<CountingParticipant>,
        registered_extra_id: Mutex<Option<ParticipantId>>,
    }

    impl MemoryTrimParticipant for ReentrantParticipant {
        fn name(&self) -> &'static str {
            "reentrant"
        }

        fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
            if let Some(id) = self.self_id.lock().expect("self_id lock").take() {
                assert!(self.hub.unregister(id));
            }
            let new_id = self
                .hub
                .register(Arc::clone(&self.extra) as Arc<dyn MemoryTrimParticipant>);
            *self.registered_extra_id.lock().expect("extra_id lock") = Some(new_id);
            MemoryTrimOutcome {
                bytes_freed: 128,
                entries_evicted: 1,
            }
        }
    }

    let hub = MemoryPressureHub::new();
    let extra = CountingParticipant::new("extra", 256, 2);
    let reentrant = Arc::new(ReentrantParticipant {
        hub: Arc::clone(&hub),
        self_id: Mutex::new(None),
        extra: Arc::clone(&extra),
        registered_extra_id: Mutex::new(None),
    });
    let id = hub.register(Arc::clone(&reentrant) as Arc<dyn MemoryTrimParticipant>);
    *reentrant.self_id.lock().expect("self_id lock") = Some(id);

    let r1 = hub.notify(MemoryPressureLevel::Moderate);
    assert_eq!(r1.participants_notified, 1);
    assert_eq!(r1.bytes_freed, 128);
    assert_eq!(r1.entries_evicted, 1);
    assert_eq!(hub.len(), 1);
    assert_eq!(extra.calls.load(Ordering::Relaxed), 0);

    // Subsequent notify reaches the newly registered participant and not the unregistered one.
    let r2 = hub.notify(MemoryPressureLevel::Critical);
    assert_eq!(r2.participants_notified, 1);
    assert_eq!(r2.bytes_freed, 256);
    assert_eq!(r2.entries_evicted, 2);
    assert_eq!(extra.calls.load(Ordering::Relaxed), 1);

    let extra_id = reentrant
        .registered_extra_id
        .lock()
        .expect("extra_id lock")
        .expect("extra participant registered");
    assert!(hub.unregister(extra_id));
    assert!(hub.is_empty());
}

#[test]
fn notify_is_strictly_zero_alloc_across_0_1_8_and_64_participants() {
    assert_counts_only_this_thread();
    // Positive control probe: prove CountingAlloc observes real allocations.
    let (_, probe) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        std::hint::black_box(v);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must record >= 1 allocation");

    for n in [0usize, 1, 8, 64] {
        let hub = MemoryPressureHub::new();
        let mut participants = Vec::with_capacity(n);
        for _ in 0..n {
            let p = CountingParticipant::new("bench-p", 64, 1);
            hub.register(Arc::clone(&p) as Arc<dyn MemoryTrimParticipant>);
            participants.push(p);
        }
        // Warm one notify pass.
        let warm = hub.notify(MemoryPressureLevel::Moderate);
        assert_eq!(warm.participants_notified, n);

        let (report, allocs) = count_allocs(|| hub.notify(MemoryPressureLevel::Critical));
        assert_eq!(
            allocs, 0,
            "MemoryPressureHub::notify with {n} participants allocated {allocs} times"
        );
        assert_eq!(report.participants_notified, n);
        assert_eq!(report.bytes_freed, n * 64);
        assert_eq!(report.entries_evicted, n);
        let abi = report.to_abi();
        assert_eq!(abi.participants_notified, n as u32);
        assert_eq!(abi.bytes_freed, (n * 64) as u64);
        assert_eq!(abi.entries_evicted, n as u64);
    }
}

#[test]
fn notify_report_saturates_overflowing_totals() {
    struct HugeParticipant;
    impl MemoryTrimParticipant for HugeParticipant {
        fn name(&self) -> &'static str {
            "huge"
        }
        fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
            MemoryTrimOutcome {
                bytes_freed: usize::MAX - 10,
                entries_evicted: usize::MAX - 5,
            }
        }
    }

    let hub = MemoryPressureHub::new();
    hub.register(Arc::new(HugeParticipant));
    hub.register(Arc::new(HugeParticipant));

    let report = hub.notify(MemoryPressureLevel::Critical);
    assert_eq!(report.participants_notified, 2);
    assert_eq!(report.bytes_freed, usize::MAX);
    assert_eq!(report.entries_evicted, usize::MAX);
}

#[test]
fn dead_weaks_prune_with_one_snapshot_rebuild_then_notify_is_zero_alloc() {
    assert_counts_only_this_thread();
    let hub = MemoryPressureHub::new();

    // Register 40 weak participants and drop them all.
    let mut dead_arcs = Vec::with_capacity(40);
    for _ in 0..40 {
        let p = CountingParticipant::new("dead", 16, 1);
        let weak: Weak<dyn MemoryTrimParticipant> =
            Arc::downgrade(&(Arc::clone(&p) as Arc<dyn MemoryTrimParticipant>));
        hub.register_weak(weak);
        dead_arcs.push(p);
    }
    drop(dead_arcs);

    // Register 5 live participants after the 40 dead entries.
    let mut live_arcs = Vec::with_capacity(5);
    for _ in 0..5 {
        let p = CountingParticipant::new("live", 128, 2);
        hub.register(Arc::clone(&p) as Arc<dyn MemoryTrimParticipant>);
        live_arcs.push(p);
    }
    assert_eq!(hub.len(), 45);

    // Pruning publishes one rebuilt copy-on-write snapshot (bounded allocations, only when
    // entries died); every later broadcast allocates nothing.
    let (report, allocs) = count_allocs(|| hub.notify(MemoryPressureLevel::Background));
    assert!(allocs <= 2, "pruning rebuilt the snapshot with {allocs} allocations");
    let (_, steady_allocs) = count_allocs(|| hub.notify(MemoryPressureLevel::Background));
    assert_eq!(steady_allocs, 0, "steady-state notify must not allocate");
    assert_eq!(report.participants_notified, 5);
    assert_eq!(report.bytes_freed, 5 * 128);
    assert_eq!(report.entries_evicted, 5 * 2);
    assert_eq!(hub.len(), 5, "all 40 dead weak entries must be pruned");
    for p in &live_arcs {
        assert_eq!(p.calls.load(Ordering::Relaxed), 2);
    }
}

/// Registers and unregisters participants from inside `trim_memory` (re-entrancy) while other
/// threads register concurrently: no deadlock, and each participant present at the start of a
/// broadcast is called exactly once.
#[test]
fn reentrant_and_concurrent_registration_during_notify() {
    struct Reentrant {
        hub: Arc<MemoryPressureHub>,
        calls: AtomicUsize,
    }
    impl MemoryTrimParticipant for Reentrant {
        fn name(&self) -> &'static str {
            "reentrant"
        }
        fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let id = self.hub.register(CountingParticipant::new("late", 1, 1));
            assert!(self.hub.unregister(id));
            MemoryTrimOutcome::default()
        }
    }
    let hub = MemoryPressureHub::new();
    let reentrant = Arc::new(Reentrant { hub: Arc::clone(&hub), calls: AtomicUsize::new(0) });
    hub.register(reentrant.clone());
    let report = hub.notify(MemoryPressureLevel::Moderate);
    assert_eq!((report.participants_notified, reentrant.calls.load(Ordering::Relaxed)), (1, 1));

    std::thread::scope(|scope| {
        for t in 0..4 {
            let hub = &hub;
            scope.spawn(move || {
                for _ in 0..100 {
                    if t % 2 == 0 {
                        let id = hub.register(CountingParticipant::new("churn", 1, 1));
                        hub.unregister(id);
                    } else {
                        hub.notify(MemoryPressureLevel::Moderate);
                    }
                }
            });
        }
    });
    assert_eq!(hub.len(), 1);
}
