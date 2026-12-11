use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;
use nativeview_reactive::{
    create_effect, flush, slot_key, FlushMode, Memo, ReactiveRuntime, Signal, SlabConflictPolicy,
    Trigger,
};
use std::cell::Cell;
use std::rc::Rc;

fn bench_signal_set_and_effect(c: &mut Criterion) {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, _sink) = rt.run(|| {
        let sig = Signal::new(0u64);
        let sink = Rc::new(Cell::new(0u64));
        let sink_c = Rc::clone(&sink);
        create_effect(move || {
            sink_c.set(sig.get());
        });
        flush();
        (sig, sink)
    });
    let mut v = 1u64;
    c.bench_function("reactive/signal_set_and_effect_flush", |b| {
        b.iter(|| {
            v = v.wrapping_add(1);
            rt.run(|| {
                sig.set(black_box(v));
                flush();
            });
        });
    });
}

fn bench_diamond_memos(c: &mut Criterion) {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (root, leaf) = rt.run(|| {
        let root = Signal::new(1i64);
        let left = Memo::new(move || root.get() * 2);
        let right = Memo::new(move || root.get() + 7);
        let mid_a = Memo::new(move || left.get() + right.get());
        let mid_b = Memo::new(move || left.get() - right.get());
        let leaf = Memo::new(move || mid_a.get() ^ mid_b.get());
        let _ = leaf.get();
        (root, leaf)
    });
    let mut v = 2i64;
    c.bench_function("reactive/diamond_memo_6_nodes", |b| {
        b.iter(|| {
            v = v.wrapping_add(1);
            rt.run(|| {
                root.set(black_box(v));
                black_box(leaf.get());
            });
        });
    });
}

fn bench_state_slab_dump_restore(c: &mut Criterion) {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        for i in 0..64u32 {
            let s = Signal::new_keyed(slot_key(&format!("num_{i}")), i * 10);
            s.set(i * 10 + 1);
        }
        for i in 0..16u32 {
            let s = Signal::new_keyed(slot_key(&format!("str_{i}")), format!("label_{i}"));
            s.set_str("updated_value");
        }
    });

    c.bench_function("reactive/state_slab_dump_80_slots", |b| {
        b.iter(|| black_box(rt.dump_all_state()));
    });

    let snap = rt.dump_all_state();
    c.bench_function("reactive/state_slab_load_validate_80_slots", |b| {
        b.iter(|| {
            let rt2 = ReactiveRuntime::new();
            rt2.load_state_snapshot(black_box(&snap))
                .expect("valid snapshot");
            black_box(rt2);
        });
    });

    c.bench_function("reactive/state_slab_stage_hot_reload_3way", |b| {
        b.iter(|| {
            let rt2 = ReactiveRuntime::new();
            rt2.stage_hot_reload(
                Some(black_box(&snap)),
                black_box(&snap),
                SlabConflictPolicy::PreferLocal,
            )
            .expect("valid 3-way stage");
            black_box(rt2);
        });
    });
}

fn bench_trigger_fanout(c: &mut Criterion) {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (trig, _count) = rt.run(|| {
        let trig = Trigger::new();
        let count = Rc::new(Cell::new(0u64));
        for _ in 0..16 {
            let c_ref = Rc::clone(&count);
            create_effect(move || {
                trig.track();
                c_ref.set(c_ref.get().wrapping_add(1));
            });
        }
        flush();
        (trig, count)
    });

    c.bench_function("reactive/trigger_fanout_16_effects", |b| {
        b.iter(|| {
            rt.run(|| {
                trig.notify();
                flush();
            });
        });
    });
}

fn bench_tls_hot_paths(c: &mut Criterion) {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, memo) = rt.run(|| {
        let sig = Signal::new(42u64);
        let memo = Memo::new(move || sig.get().wrapping_mul(3));
        let _ = memo.get();
        (sig, memo)
    });

    rt.run(|| {
        c.bench_function("reactive/signal_get_1k", |b| {
            b.iter(|| {
                let mut acc = 0u64;
                for _ in 0..1_000 {
                    acc = acc.wrapping_add(sig.get());
                }
                black_box(acc)
            });
        });

        let mut v = 1u64;
        c.bench_function("reactive/signal_set_manual_1k", |b| {
            b.iter(|| {
                for _ in 0..1_000 {
                    v = v.wrapping_add(1);
                    sig.set(black_box(v));
                }
            });
        });

        let _ = memo.get();
        c.bench_function("reactive/memo_get_clean_1k", |b| {
            b.iter(|| {
                let mut acc = 0u64;
                for _ in 0..1_000 {
                    acc = acc.wrapping_add(memo.get());
                }
                black_box(acc)
            });
        });
    });
}

criterion_group!(
    benches,
    bench_signal_set_and_effect,
    bench_diamond_memos,
    bench_state_slab_dump_restore,
    bench_trigger_fanout,
    bench_tls_hot_paths
);
criterion_main!(benches);
