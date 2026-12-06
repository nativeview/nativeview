//! Criterion benchmarks for `nativeview-app`: `ReactiveRuntimeApp` frame ticks, `HostProps`
//! zero-copy lookups, `StateSlab` snapshot dump/restore, and `DirectEventBus` dispatch.

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{BinWriter, FrameId, HostServiceId, SurfaceId};
use nativeview_app::prelude::*;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_reactive::{FlatStr, Signal};

fn bench_runtime_app_frame_tick(c: &mut Criterion) {
    let signals_h = Rc::new(RefCell::new(Vec::<Signal<f32>>::with_capacity(16)));
    let sh = Rc::clone(&signals_h);
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let mut root = Node::new();
        for _ in 0..16 {
            let s = Signal::new(1.0f32);
            sh.borrow_mut().push(s);
            root = root.child(Node::new().opacity(s));
        }
        root
    });
    let _ = app.frame(FrameId(1));
    let sigs = signals_h.borrow().clone();

    let mut fid = 2u64;
    c.bench_function("reactive_runtime_app_frame_clean", |b| {
        b.iter(|| {
            fid += 1;
            let is_clean = matches!(app.frame(FrameId(fid)), AppFrame::Clean);
            black_box(is_clean)
        });
    });

    let mut opacity = 0.5f32;
    c.bench_function("reactive_runtime_app_frame_16_dirty_scalars", |b| {
        b.iter(|| {
            fid += 1;
            opacity = if opacity > 0.8 { 0.2 } else { opacity + 0.1 };
            app.surface().run_in_runtime(|| {
                for &s in &sigs {
                    s.set(opacity);
                }
            });
            let dirty = matches!(app.frame(FrameId(fid)), AppFrame::Direct { .. });
            black_box(dirty)
        });
    });
}

fn bench_host_props_reads(c: &mut Criterion) {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("title").str("Dashboard");
        m.key("count").i64(128);
        m.key("ratio").f64(0.875);
        m.key("enabled").bool(true);
    });
    let bytes = w.finish().expect("encode props");
    app.set_props_binary(&bytes).expect("set props");
    let _ = app.frame(FrameId(1));

    c.bench_function("host_props_zero_copy_reads", |b| {
        b.iter(|| {
            let props = app.host_props();
            let count = props.get_i64(black_box("count")).unwrap_or(0);
            let ratio = props.get_f64(black_box("ratio")).unwrap_or(0.0);
            let enabled = props.get_bool(black_box("enabled")).unwrap_or(false);
            let title_len = props.get_str_with(black_box("title"), str::len).unwrap_or(0);
            black_box((count, ratio, enabled, title_len))
        });
    });
}

fn bench_state_slab_snapshot_dump_and_restore(c: &mut Criterion) {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let mut root = Node::new();
        for i in 0..32i32 {
            let s = Signal::persisted(&format!("counter_{i}"), i * 10);
            let label = Signal::persisted(&format!("label_{i}"), FlatStr::from("item"));
            root = root.child(
                Node::new()
                    .opacity(move || (s.get() as f32) * 0.001)
                    .child(Text(label)),
            );
        }
        root
    });
    let _ = app.frame(FrameId(1));

    c.bench_function("state_slab_snapshot_dump_64_slots", |b| {
        b.iter(|| {
            let bytes = app.snapshot_all_state();
            black_box(bytes.len())
        });
    });

    let snapshot = app.snapshot_all_state().to_vec();
    c.bench_function("state_slab_restore_and_mount_64_slots", |b| {
        b.iter(|| {
            let mut restored = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
                let mut root = Node::new();
                for i in 0..32i32 {
                    let s = Signal::persisted(&format!("counter_{i}"), 0i32);
                    let label = Signal::persisted(&format!("label_{i}"), FlatStr::from(""));
                    root = root.child(
                        Node::new()
                            .opacity(move || (s.get() as f32) * 0.001)
                            .child(Text(label)),
                    );
                }
                root
            });
            restored
                .restore_state_checked(black_box(&snapshot))
                .expect("restore");
            let _ = restored.frame(FrameId(1));
            black_box(restored.hydration_report().adopted)
        });
    });
}

fn bench_direct_event_bus_dispatch(c: &mut Criterion) {
    let svc = HostServiceId(0x0088);
    let hits = Rc::new(RefCell::new(0u64));
    let h1 = Rc::clone(&hits);
    let h2 = Rc::clone(&hits);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        use_direct_event(svc, 1, move |p| *h1.borrow_mut() += p.len() as u64);
        use_direct_event(svc, 1, move |p| *h2.borrow_mut() += p.len() as u64);
        Node::new()
    });
    let _ = app.frame(FrameId(1));
    let payload = [42u8; 16];

    c.bench_function("direct_event_bus_dispatch_2_subscribers", |b| {
        b.iter(|| {
            let ok = app.dispatch_direct_event(svc, 1, 0, black_box(&payload));
            black_box((ok, *hits.borrow()))
        });
    });
}

criterion_group!(
    benches,
    bench_runtime_app_frame_tick,
    bench_host_props_reads,
    bench_state_slab_snapshot_dump_and_restore,
    bench_direct_event_bus_dispatch
);
criterion_main!(benches);
