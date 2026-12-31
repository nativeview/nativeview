//! CountingAlloc 0-allocation proofs (`[INV:zero-alloc-signal-update]`).
//!
//! Proves **0 heap allocations** in steady state for:
//! 1. Subscribed `Signal<u64>::set` + `Effect` flush
//! 2. Subscribed `Signal<String>::set_str` (within size class) + `Effect` flush
//! 3. `Trigger::notify` + subscribed `Effect` flush
//! 4. Push-Pull `Memo` diamond update + `Effect` flush
//! 5. `SharedAtomBridge::sync_dirty()` clean tick AND dirty tick + `Effect` flush

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::task::Waker;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    ancestor_owner_will_run, create_child_scope, create_effect, create_effect_in_scope,
    create_effect_with_payload, dispose_scope, effect_direct_dep_version_sum, effect_dirty_count,
    effect_will_run, flush, flush_with_payload, has_pending_ancestor_owner,
    has_pending_payload_ancestor_owner, has_pending_wave_effects, in_scope, is_effect_pending,
    is_payloadless_flush, provide_context_in_scope, register_drain_hook, scope_fault_epoch,
    throw_ui_error, use_shared_signal, ChildPlace, CopyProp, ErrorContext, FieldSignal, FlushMode,
    LocalSignal, Memo, ReactiveRuntime, ReadSignal, ScopeId, SharedAtomBridge, SharedSignal,
    Signal, Trigger,
};
use nativeview_test_support::measure_allocs;

#[test]
fn counting_alloc_positive_control_detects_heap_allocation() {
    let (_, stats) = measure_allocs(|| black_box(Box::new(0u8)));
    assert!(
        stats.allocs >= 1,
        "CountingAlloc positive control must observe at least 1 allocation, got {stats:?}"
    );
}

#[test]
fn subscribed_signal_set_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, sink) = rt.run(|| {
        let sig = Signal::new(0u64);
        let sink = Rc::new(Cell::new(0u64));
        let s_c = Rc::clone(&sink);
        create_effect(move || {
            s_c.set(sig.get());
        });
        flush();
        // Warm up steady state once so all Vec capacities are primed.
        sig.set(1);
        flush();
        (sig, sink)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for i in 2..102u64 {
                sig.set(i);
                flush();
            }
        });
    });

    assert_eq!(sink.get(), 101);
    assert_eq!(
        stats.allocs, 0,
        "subscribed Signal::set + Effect flush must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn subscribed_flat_string_set_str_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, len_sink) = rt.run(|| {
        let sig = Signal::new(String::from("hello_world"));
        let len_sink = Rc::new(Cell::new(0usize));
        let l_c = Rc::clone(&len_sink);
        create_effect(move || {
            sig.with_view(|s: &str| l_c.set(s.len()));
        });
        flush();
        sig.set_str("warmed_up!");
        flush();
        (sig, len_sink)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..50 {
                sig.set_str("alpha_1234");
                flush();
                sig.set_str("beta_56789");
                flush();
            }
        });
    });

    assert_eq!(len_sink.get(), 10);
    assert_eq!(
        stats.allocs, 0,
        "Signal<String>::set_str (same size class) + with_view Effect must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn trigger_notify_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (trig, hits) = rt.run(|| {
        let trig = Trigger::new();
        let hits = Rc::new(Cell::new(0u64));
        for _ in 0..4 {
            let h = Rc::clone(&hits);
            create_effect(move || {
                trig.track();
                h.set(h.get() + 1);
            });
        }
        flush();
        trig.notify();
        flush();
        (trig, hits)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..100 {
                trig.notify();
                flush();
            }
        });
    });

    assert_eq!(hits.get(), 4 * 102);
    assert_eq!(
        stats.allocs, 0,
        "Trigger::notify + 4 inline subscribers Effect flush must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn push_pull_memo_diamond_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (root, out) = rt.run(|| {
        let root = Signal::new(1i64);
        let left = Memo::new(move || root.get() * 2);
        let right = Memo::new(move || root.get() + 5);
        let combined = Memo::new(move || left.get() + right.get());
        let out = Rc::new(Cell::new(0i64));
        let o_c = Rc::clone(&out);
        create_effect(move || {
            o_c.set(combined.get());
        });
        flush();
        root.set(2);
        flush();
        (root, out)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for v in 3..53i64 {
                root.set(v);
                flush();
            }
        });
    });

    assert_eq!(out.get(), 52 * 2 + (52 + 5));
    assert_eq!(
        stats.allocs, 0,
        "Push-Pull Memo diamond + Effect flush must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn shared_atom_clean_and_dirty_tick_are_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge = SharedAtomBridge::new(SurfaceId::new(7, 0));
    let shared = SharedSignal::new(0u64);
    let sink = Rc::new(Cell::new(0u64));

    rt.run(|| {
        bridge.install_in_scope(ScopeId::ROOT);
        let h = use_shared_signal(&shared);
        let s_c = Rc::clone(&sink);
        create_effect(move || {
            s_c.set(h.get());
        });
        flush();
        // Prime steady state.
        shared.set(1);
        bridge.sync_dirty();
        flush();
    });

    // 1. Clean tick = 0 allocs!
    let (changed, clean_stats) = measure_allocs(|| {
        let mut any = false;
        for _ in 0..1000 {
            any |= bridge.sync_dirty();
        }
        any
    });
    assert!(!changed);
    assert_eq!(
        clean_stats.allocs, 0,
        "SharedAtomBridge clean tick must be 0 allocs, got {clean_stats:?}"
    );

    // 2. Dirty tick + Effect flush = 0 allocs!
    let (_, dirty_stats) = measure_allocs(|| {
        rt.run(|| {
            for v in 2..52u64 {
                shared.set(v);
                assert!(bridge.sync_dirty());
                flush();
            }
        });
    });
    assert_eq!(sink.get(), 51);
    assert_eq!(
        dirty_stats.allocs, 0,
        "SharedAtomBridge dirty tick + Effect flush must be 0 allocs, got {dirty_stats:?}"
    );

    bridge.clear_for_drop();
}

#[test]
fn poll_work_with_drain_hooks_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let sw = rt.surface_waker();
    let ticks = Rc::new(Cell::new(0usize));
    let t_c = Rc::clone(&ticks);
    rt.run(|| {
        register_drain_hook(ScopeId::ROOT, move || {
            t_c.set(t_c.get() + 1);
        })
        .expect("drain hook");
    });

    let waker = Waker::noop();
    // Warm up once.
    sw.wake();
    let _ = rt.poll_work(waker);
    assert_eq!(ticks.get(), 1);

    let (_, stats) = measure_allocs(|| {
        for _ in 0..50 {
            sw.wake();
            let _ = rt.poll_work(waker);
        }
    });
    assert_eq!(ticks.get(), 51);
    assert_eq!(
        stats.allocs, 0,
        "poll_work with drain hooks must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn dispose_scope_steady_state_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    // Warm up free lists and VecDeque capacities with two full scopes first.
    let s1 = rt.run(|| {
        let s = create_child_scope(ScopeId::ROOT).expect("s1");
        let sig = Signal::new_in_scope(s, 1i32);
        let _m = Memo::new_in_scope(s, move || sig.get() + 1);
        let _t = Trigger::new_in_scope(s);
        create_effect_in_scope(s, move || {
            let _ = sig.get();
        });
        register_drain_hook(s, || {}).expect("hook");
        flush();
        s
    });
    rt.dispose_scope(s1);

    // Prepare the scope to measure disposal of (allocations happen during setup, not disposal).
    let target = rt.run(|| {
        let s = create_child_scope(ScopeId::ROOT).expect("target");
        let sig = Signal::new_in_scope(s, 2i32);
        let _m = Memo::new_in_scope(s, move || sig.get() + 1);
        let _t = Trigger::new_in_scope(s);
        create_effect_in_scope(s, move || {
            let _ = sig.get();
        });
        register_drain_hook(s, || {}).expect("hook");
        flush();
        s
    });

    let (_, stats) = measure_allocs(|| {
        rt.dispose_scope(target);
    });
    assert_eq!(
        stats.allocs, 0,
        "dispose_scope in steady state (effect + memo + flat signal + trigger + drain hook) must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn vec_set_at_fixed_width_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let vec_sig = rt.run(|| {
        let v = Signal::new(vec![1i32, 2, 3, 4]);
        // Warm up once.
        assert!(v.set_at(1, 20));
        v
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for i in 0..50i32 {
                assert!(vec_sig.set_at(1, 100 + i));
            }
        });
    });
    assert_eq!(rt.run(|| vec_sig.get()), vec![1, 149, 3, 4]);
    assert_eq!(
        stats.allocs, 0,
        "Signal<Vec<i32>>::set_at must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn copy_prop_from_read_signal_flat_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let sig = rt.run(|| Signal::new(77i32));

    let (val, stats) = measure_allocs(|| {
        rt.run(|| {
            let mut sum = 0i32;
            for _ in 0..100 {
                let rs = sig.read_only();
                let cp = CopyProp::from_read_signal(rs);
                sum += black_box(cp.get());
            }
            black_box(sum)
        })
    });
    assert_eq!(val, 7700);
    assert_eq!(
        stats.allocs, 0,
        "CopyProp::from_read_signal(Signal::read_only()) + get() must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn signal_get_set_memo_get_and_effect_flush_1k_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, memo, sink) = rt.run(|| {
        let sig = Signal::new(1u64);
        let memo = Memo::new(move || sig.get().wrapping_mul(3));
        let sink = Rc::new(Cell::new(0u64));
        let sink_c = Rc::clone(&sink);
        create_effect(move || {
            sink_c.set(memo.get());
        });
        flush();
        // Warm up steady state.
        sig.set(2);
        flush();
        (sig, memo, sink)
    });

    let (sum, stats) = measure_allocs(|| {
        rt.run(|| {
            let mut acc = 0u64;
            for i in 3..1_003u64 {
                sig.set(black_box(i));
                flush();
                acc = acc.wrapping_add(black_box(sig.get()));
                acc = acc.wrapping_add(black_box(memo.get()));
            }
            black_box(acc)
        })
    });
    assert_ne!(sum, 0);
    assert_eq!(sink.get(), 1_002 * 3);
    assert_eq!(
        stats.allocs, 0,
        "1,000x Signal::set + flush + Signal::get + Memo::get must perform 0 allocs, got {stats:?}"
    );
}

#[test]
fn callsite_child_scope_and_child_place_steady_state_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    // Pre-warm parent `children` capacity, scope `free_list`, and inline `CallsiteOrdinals`
    // (2 distinct callsites <= 4 inline slots).
    let (parent, place) = rt.run(|| {
        let parent = create_child_scope(ScopeId::ROOT).expect("parent");
        let warm_a = create_child_scope(parent).expect("warm_a");
        let warm_b = create_child_scope(parent).expect("warm_b");
        let place = ChildPlace::reserve(parent);
        let warm_p = place.create_scope().expect("warm_p");
        dispose_scope(warm_a);
        dispose_scope(warm_b);
        dispose_scope(warm_p);
        (parent, place)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..50 {
                let s = create_child_scope(parent).expect("child");
                dispose_scope(s);
                let b = place.create_scope().expect("branch");
                dispose_scope(b);
            }
        })
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state create_child_scope + ChildPlace::create_scope + dispose_scope must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn causal_pending_queries_are_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
    let leaf_cb = Rc::clone(&leaf_slot);
    let (sig, eff) = rt.run(|| {
        let sig = Signal::new(1i32);
        let memo = Memo::new(move || sig.get() > 0);
        let eff = create_effect(move || {
            let _ = memo.get();
        });
        let parent = ScopeId::ROOT;
        create_effect(move || {
            if memo.get() {
                nativeview_reactive::untrack(|| {
                    let b = create_child_scope(parent).expect("branch");
                    leaf_cb.set(Some(b));
                });
            }
        });
        (sig, eff)
    });
    rt.flush();
    // Prime steady state once so internal scratch pools are warm before measuring.
    rt.run(|| {
        sig.set(2);
        flush();
    });
    let leaf = leaf_slot.get().expect("leaf");
    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for v in 3..53i32 {
                sig.set(v);
                assert!(is_effect_pending(eff));
                assert!(has_pending_ancestor_owner(leaf));
                assert!(!effect_will_run(eff));
                assert!(!ancestor_owner_will_run(leaf));
                assert!(!has_pending_payload_ancestor_owner(leaf));
                assert!(has_pending_wave_effects());
                assert!(!is_payloadless_flush());
                assert!(effect_dirty_count(eff) > 0);
                assert_eq!(effect_direct_dep_version_sum(eff), 0);
                flush();
            }
        })
    });
    assert_eq!(
        stats.allocs, 0,
        "causal pending queries + Memo early-cutoff check must perform 0 allocs, got {stats:?}"
    );
}

#[test]
fn pass26_payload_queries_direct_deps_fault_clear_and_payloadless_flush_are_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let payload_leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
    let pl_cb = Rc::clone(&payload_leaf_slot);
    let (
        sig,
        local,
        trig,
        store_data,
        store_trig,
        field,
        memo,
        direct_eff,
        err_ctx,
        fault_child,
        fault_sig,
    ) = rt.run(|| {
            let sig = Signal::new(1i32);
            let local = LocalSignal::new(1i32);
            let trig = Trigger::new();
            let store_data = LocalSignal::new((1i32, 2i32));
            let store_trig = Trigger::new();
            let field = FieldSignal::project_local(store_data, store_trig, |s| &s.0);
            let memo = Memo::new(move || sig.get() > 0);

            // (b) Effect with real non-empty direct deps across Signal, LocalSignal, FieldSignal, Trigger.
            let direct_eff = create_effect(move || {
                let _ = sig.get();
                let _ = local.get();
                let _ = field.get();
                trig.track();
            });

            // (a) Real create_effect_with_payload ancestor owning a child scope.
            let parent = ScopeId::ROOT;
            create_effect_with_payload(move |_| {
                let _ = memo.get();
                if pl_cb.get().is_none() {
                    let b = create_child_scope(parent).expect("payload branch");
                    pl_cb.set(Some(b));
                }
            });

            // (c) ErrorContext subtree with <= 16 effects for clear_subtree_faults zero-alloc check.
            let bscope = create_child_scope(ScopeId::ROOT).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            let fault_child = create_child_scope(bscope).expect("fault_child");
            let fault_sig = Signal::new(0i32);
            in_scope(fault_child, || {
                for _ in 0..4 {
                    create_effect(move || {
                        let _ = fault_sig.get();
                    });
                }
            });

            (
                sig,
                local,
                trig,
                store_data,
                store_trig,
                field,
                memo,
                direct_eff,
                err_ctx,
                fault_child,
                fault_sig,
            )
        });
    let mut dummy_payload = ();
    rt.run(|| {
        let _ = flush_with_payload(&mut dummy_payload);
    });
    let payload_leaf = payload_leaf_slot.get().expect("payload_leaf");

    // Warm steady state for all queues/slabs before measuring.
    rt.run(|| {
        sig.set(2);
        local.set(2);
        store_data.with_mut(|s| s.0 = 2);
        store_trig.notify();
        trig.notify();
        let _ = flush();
        let _ = flush_with_payload(&mut dummy_payload);
        in_scope(fault_child, || throw_ui_error("warm"));
        fault_sig.set(1);
        err_ctx.clear_errors();
        let _ = flush();
    });

    // (a)+(b)+(d)+(F9): has_pending_payload_ancestor_owner, effect_direct_dep_version_sum,
    // Signal::version, ReadSignal::direct_version (Flat/Local/Field/Memo), and payload-less flush()
    // must perform 0 heap allocations.
    let (r_flat, r_local, r_field, r_memo) = (
        ReadSignal::from(sig),
        ReadSignal::from(local),
        ReadSignal::from(field),
        ReadSignal::from(memo),
    );
    let (_, stats_queries) = measure_allocs(|| {
        rt.run(|| {
            let mut prev_sum = effect_direct_dep_version_sum(direct_eff);
            assert!(prev_sum > 0);
            for v in 3..23i32 {
                // Early-cutoff false branch (sig > 0 unchanged)
                sig.set(v);
                assert!(!has_pending_payload_ancestor_owner(payload_leaf));
                assert!(sig.version() > 0);
                assert_eq!(r_flat.direct_version(), sig.version());
                assert!(r_local.direct_version() > 0);
                assert!(r_field.direct_version() > 0);
                assert_eq!(r_memo.direct_version(), 0);
                let s1 = effect_direct_dep_version_sum(direct_eff);
                assert_ne!(s1, prev_sum);
                prev_sum = s1;

                local.set(v);
                let s2 = effect_direct_dep_version_sum(direct_eff);
                assert_ne!(s2, prev_sum);
                prev_sum = s2;

                store_data.with_mut(|d| d.0 = v);
                store_trig.notify();
                let s3 = effect_direct_dep_version_sum(direct_eff);
                assert_ne!(s3, prev_sum);
                prev_sum = s3;

                trig.notify();
                let s4 = effect_direct_dep_version_sum(direct_eff);
                assert_ne!(s4, prev_sum);

                // True branch (memo flips sign -> WithPayload ancestor will run) + payload-less flush()
                sig.set(-v);
                assert!(has_pending_payload_ancestor_owner(payload_leaf));
                let _ = flush();
                assert!(has_pending_payload_ancestor_owner(payload_leaf));
                let _ = flush_with_payload(&mut dummy_payload);
                // Restore positive polarity so the next iteration's `sig.set(v)` hits Memo early cutoff.
                sig.set(v);
                let _ = flush_with_payload(&mut dummy_payload);
                prev_sum = effect_direct_dep_version_sum(direct_eff);
            }
        })
    });
    assert_eq!(
        stats_queries.allocs, 0,
        "F9+F10 payload ancestor query, direct dep version sum, and payload-less flush must perform 0 allocs, got {stats_queries:?}"
    );

    // (c): clear_subtree_faults (<= 16 effects, warm wave capacity) must perform 0 heap allocations.
    rt.run(|| {
        in_scope(fault_child, || throw_ui_error("fault"));
        fault_sig.set(99);
    });
    let (_, stats_clear) = measure_allocs(|| {
        rt.run(|| {
            assert!(scope_fault_epoch(fault_child) > 0);
            err_ctx.clear_errors();
            let _ = flush();
            assert!(scope_fault_epoch(fault_child) > 0);
        })
    });
    assert_eq!(
        stats_clear.allocs, 0,
        "F10 clear_subtree_faults (<= 16 effects) must perform 0 allocs, got {stats_clear:?}"
    );
}
