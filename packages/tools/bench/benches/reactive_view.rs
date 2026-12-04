//! Apples-to-apples `ReactiveSurface` (`nativeview-view`) Criterion benchmarks mirroring
//! `benches/dioxus.rs` and core reactive workloads:
//! - Counter surface initial frame NV02 render, Press -> incremental NV02 diff, and Tier-1 hot patch
//! - 32-row mount + NV02 encode
//! - 32-node same-value and changed-value reactive updates (scalar, `TypedStyle`, `FlatStr`)
//! - 4-deep pointer event bubbling

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, SurfaceId,
    TimestampUs, NV_TABLE_INTERACTION,
};
use nativeview_bench::create_bench_reactive_surface;
use nativeview_engine::HotPatchMsg;
use nativeview_reactive::{FlatStr, LocalSignal, Signal};
use nativeview_store::{FlatResource, NodeStore, RowPatch};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, Visual};
use nativeview_view::prelude::*;

fn find_pressable_node_id(store: &NodeStore) -> NodeId {
    store
        .live_nodes()
        .find_map(|id| {
            store
                .try_row::<Interaction>(id)?
                .listeners()
                .contains(InteractionEvent::Press)
                .then_some(id)
        })
        .expect("pressable node in BenchReactiveCounterApp")
}

fn bench_counter_surface(c: &mut Criterion) {
    let mut group = c.benchmark_group("reactive_view");

    // 1. Initial frame mount + NV02 render (mirrors dioxus/initial_frame_render).
    group.bench_function("initial_frame_render", |b| {
        b.iter_batched(
            create_bench_reactive_surface,
            |mut surface| black_box(surface.render_nv02_slice(FrameId(1)).len()),
            BatchSize::SmallInput,
        );
    });

    // 2. Incremental state update diff (Press event -> signal increment -> reconcile + NV02 encode).
    let mut surface = create_bench_reactive_surface();
    let _ = surface.render_nv02_slice(FrameId(1));
    let btn_id = find_pressable_node_id(surface.store());
    let mut frame_id = FrameId(1);
    let mut ev_buf = EventBatchBuf::with_capacity(1, 0);

    group.bench_function("incremental_state_update_diff", |b| {
        b.iter(|| {
            frame_id = frame_id.next();
            ev_buf.clear();
            ev_buf.push_press(
                SurfaceId::ROOT,
                btn_id,
                TimestampUs(frame_id.raw() * 16_000),
                40.0,
                20.0,
            );
            let handled = surface.dispatch_events(ev_buf.as_validated());
            debug_assert!(handled);
            black_box(surface.render_nv02_slice(frame_id).len())
        });
    });

    // 3. Tier-1 hot patch application (enqueue TemplatePatch + render NV02 delta).
    let mut patch_surface = create_bench_reactive_surface();
    let _ = patch_surface.render_nv02_slice(FrameId(1));
    let mut generation = 1u64;
    let mut pframe = FrameId(1);

    let mut words_a = Vec::new();
    let mut rp_a = RowPatch::new();
    rp_a.set(Visual::OPACITY, 0.85);
    assert!(FlatResource::write_words(&rp_a, &mut words_a));
    let mut words_b = Vec::new();
    let mut rp_b = RowPatch::new();
    rp_b.set(Visual::OPACITY, 0.95);
    assert!(FlatResource::write_words(&rp_b, &mut words_b));

    group.bench_function("tier1_hot_patch_apply", |b| {
        b.iter(|| {
            generation += 1;
            pframe = pframe.next();
            let words = if generation.is_multiple_of(2) {
                &words_a
            } else {
                &words_b
            };
            let patch = HotPatchMsg::TemplatePatch {
                generation,
                template_key: 0,
                node_path: Vec::new(),
                target_test_id: Some("bench-eyebrow".to_owned()),
                row_patch_words: words.clone(),
                text_updates: vec![(0, format!("Hot Patch Gen {generation}"))],
                text_replacements: Vec::new(),
            };
            let accepted = patch_surface.enqueue_hot_patch(&patch);
            debug_assert!(accepted);
            black_box(patch_surface.render_nv02_slice(pframe).len())
        });
    });

    // 4. 32-row mount + NV02 encode.
    let mut nv02_buf = Vec::with_capacity(8192);
    group.bench_function("mount_32_rows_nv02", |b| {
        b.iter(|| {
            let mut s = ReactiveSurface::new(SurfaceId::ROOT, || {
                let row_style = TypedStyle::new()
                    .padding(8.0)
                    .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b));
                let mut container = Node::new().style(TypedStyle::col().gap(8.0));
                for i in 0..32u32 {
                    container = container.child(
                        Node::new()
                            .style(row_style.clone())
                            .child(Text(format!("Row {i}"))),
                    );
                }
                container
            });
            nv02_buf.clear();
            s.render_nv02(FrameId(1), &mut nv02_buf);
            black_box(nv02_buf.len())
        });
    });

    // 5. 32-node same-value and changed-value updates (scalar, TypedStyle, FlatStr).
    let scalar_sigs_h = Rc::new(RefCell::new(Vec::<Signal<f32>>::with_capacity(32)));
    let ssh = Rc::clone(&scalar_sigs_h);
    let mut scalar_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut container = Node::new();
        for _ in 0..32 {
            let sig = Signal::new(1.0f32);
            ssh.borrow_mut().push(sig);
            container = container.child(Node::new().opacity(sig));
        }
        container
    });
    scalar_surface.reconcile(FrameId(1));
    let scalar_sigs = scalar_sigs_h.borrow().clone();
    let mut uframe = 2u64;

    group.bench_function("update_32_nodes_same_value", |b| {
        b.iter(|| {
            uframe += 1;
            scalar_surface.run_in_runtime(|| {
                for &sig in &scalar_sigs {
                    sig.set(1.0);
                }
            });
            black_box(scalar_surface.reconcile(FrameId(uframe)).effects_union())
        });
    });

    let mut val = 0.5f32;
    group.bench_function("update_32_nodes_changed_value", |b| {
        b.iter(|| {
            uframe += 1;
            val = if val > 0.75 { 0.25 } else { val + 0.1 };
            scalar_surface.run_in_runtime(|| {
                for &sig in &scalar_sigs {
                    sig.set(val);
                }
            });
            black_box(scalar_surface.reconcile(FrameId(uframe)).effects_union())
        });
    });

    let style_sigs_h = Rc::new(RefCell::new(Vec::<LocalSignal<TypedStyle>>::with_capacity(32)));
    let sth = Rc::clone(&style_sigs_h);
    let mut style_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut container = Node::new();
        for _ in 0..32 {
            let sig = LocalSignal::new(TypedStyle::new().padding(8.0));
            sth.borrow_mut().push(sig);
            container = container.child(Node::new().style(sig));
        }
        container
    });
    style_surface.reconcile(FrameId(1));
    let style_sigs = style_sigs_h.borrow().clone();
    let style_a = TypedStyle::new()
        .padding(8.0)
        .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b));
    let style_b = TypedStyle::new()
        .padding(12.0)
        .bg(ColorRgba::rgb(0x0f, 0x17, 0x2a));
    let mut stoggle = false;

    group.bench_function("update_32_nodes_changed_style", |b| {
        b.iter(|| {
            uframe += 1;
            stoggle = !stoggle;
            let next = if stoggle { &style_a } else { &style_b };
            style_surface.run_in_runtime(|| {
                for &sig in &style_sigs {
                    sig.set(next.clone());
                }
            });
            black_box(style_surface.reconcile(FrameId(uframe)).effects_union())
        });
    });

    let text_sigs_h = Rc::new(RefCell::new(Vec::<Signal<FlatStr>>::with_capacity(32)));
    let tsh = Rc::clone(&text_sigs_h);
    let mut text_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut container = Node::new();
        for _ in 0..32 {
            let sig = Signal::new(FlatStr::from("Row 00"));
            tsh.borrow_mut().push(sig);
            container = container.child(Text(sig));
        }
        container
    });
    text_surface.reconcile(FrameId(1));
    let text_sigs = text_sigs_h.borrow().clone();
    let mut ttoggle = false;

    group.bench_function("update_32_nodes_changed_text", |b| {
        b.iter(|| {
            uframe += 1;
            ttoggle = !ttoggle;
            let s = if ttoggle { "Row AA" } else { "Row BB" };
            text_surface.run_in_runtime(|| {
                for &sig in &text_sigs {
                    sig.set_str(s);
                }
            });
            black_box(text_surface.reconcile(FrameId(uframe)).effects_union())
        });
    });

    // 6. 4-deep pointer event bubbling.
    let leaf_h = Rc::new(RefCell::new(None::<NodeRef>));
    let counter = Rc::new(RefCell::new(0u64));
    let lh = Rc::clone(&leaf_h);
    let c1 = Rc::clone(&counter);
    let c2 = Rc::clone(&counter);
    let c3 = Rc::clone(&counter);
    let c4 = Rc::clone(&counter);

    let mut bubble_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let leaf = use_node_ref();
        *lh.borrow_mut() = Some(leaf);
        Node::new()
            .on_pointer(InteractionEvent::PointerDown, move |_| *c1.borrow_mut() += 1)
            .child(
                Node::new()
                    .on_pointer(InteractionEvent::PointerDown, move |_| *c2.borrow_mut() += 1)
                    .child(
                        Node::new()
                            .on_pointer(InteractionEvent::PointerDown, move |_| {
                                *c3.borrow_mut() += 1
                            })
                            .child(
                                Node::new()
                                    .node_ref(leaf)
                                    .on_pointer(InteractionEvent::PointerDown, move |_| {
                                        *c4.borrow_mut() += 1
                                    }),
                            ),
                    ),
            )
    });
    bubble_surface.reconcile(FrameId(1));
    let leaf = bubble_surface
        .run_in_runtime(|| leaf_h.borrow().expect("leaf").get())
        .expect("mounted leaf");

    let mut bubble_batch = EventBatchBuf::with_capacity(1, 0);
    bubble_batch.push_table_event(
        NV_TABLE_INTERACTION,
        SurfaceId::ROOT,
        leaf,
        TimestampUs(1),
        InteractionEvent::PointerDown.event_id(),
        EventFlags::EMPTY,
        [10.0f32.to_bits(), 20.0f32.to_bits(), 0, 0, 0, 0],
        &[],
    );

    group.bench_function("event_bubble_4_deep", |b| {
        b.iter(|| {
            let handled = bubble_surface.dispatch_events(black_box(bubble_batch.as_validated()));
            black_box((handled, *counter.borrow()))
        });
    });

    group.finish();
}

criterion_group!(reactive_view_benches, bench_counter_surface);
criterion_main!(reactive_view_benches);
