//! Criterion benchmarks for `ReactiveSurface` (`nativeview-view`) mount, update, and diff workloads.

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_TABLE_INTERACTION,
};
use nativeview_reactive::{FlatStr, LocalSignal, Signal};
use nativeview_style::{tw, ThemeValues, TypedStyle};
use nativeview_view::prelude::*;
use nativeview_view::{MemoryPressurePolicy, RetainPolicy};

fn bench_mount_32_rows_nv02(c: &mut Criterion) {
    let mut buf = Vec::with_capacity(8192);
    c.bench_function("reactive_surface_mount_32_rows_nv02", |b| {
        b.iter(|| {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
                let mut container = Node::new().style(TypedStyle::col().gap(8.0));
                for i in 0..32u32 {
                    container = container.child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .padding(8.0)
                                    .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b)),
                            )
                            .child(Text(format!("Row {i}"))),
                    );
                }
                container
            });
            buf.clear();
            surface.render_nv02(FrameId(1), &mut buf);
            black_box(buf.len())
        });
    });
}

fn bench_steady_state_scalar_and_style_updates_32_nodes(c: &mut Criterion) {
    // 1. Same-value & changed scalar (opacity) across 32 subscribed nodes.
    let signals_h = Rc::new(RefCell::new(Vec::<Signal<f32>>::with_capacity(32)));
    let sh = Rc::clone(&signals_h);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut container = Node::new();
        for _ in 0..32 {
            let sig = Signal::new(1.0f32);
            sh.borrow_mut().push(sig);
            container = container.child(Node::new().opacity(sig));
        }
        container
    });
    surface.reconcile(FrameId(1));
    let sigs = signals_h.borrow().clone();

    let mut frame = 2u64;
    c.bench_function("reactive_surface_update_32_nodes_same_value", |b| {
        b.iter(|| {
            frame += 1;
            surface.run_in_runtime(|| {
                for &s in &sigs {
                    s.set(1.0);
                }
            });
            let changes = surface.reconcile(FrameId(frame));
            black_box(changes.effects_union())
        });
    });

    let mut val = 0.5f32;
    c.bench_function("reactive_surface_update_32_nodes_changed_scalar", |b| {
        b.iter(|| {
            frame += 1;
            val = if val > 0.75 { 0.25 } else { val + 0.1 };
            surface.run_in_runtime(|| {
                for &s in &sigs {
                    s.set(val);
                }
            });
            let changes = surface.reconcile(FrameId(frame));
            black_box(changes.effects_union())
        });
    });

    // 2. Changed `TypedStyle` across 32 nodes.
    let style_sigs_h = Rc::new(RefCell::new(Vec::<LocalSignal<TypedStyle>>::with_capacity(32)));
    let ssh = Rc::clone(&style_sigs_h);
    let mut style_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut container = Node::new();
        for _ in 0..32 {
            let sig = LocalSignal::new(TypedStyle::new().padding(8.0));
            ssh.borrow_mut().push(sig);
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
    let mut toggle = false;

    c.bench_function("reactive_surface_update_32_nodes_changed_style", |b| {
        b.iter(|| {
            frame += 1;
            toggle = !toggle;
            let next = if toggle { &style_a } else { &style_b };
            style_surface.run_in_runtime(|| {
                for &s in &style_sigs {
                    s.set(next.clone());
                }
            });
            let changes = style_surface.reconcile(FrameId(frame));
            black_box(changes.effects_union())
        });
    });

    // 3. Changed `Signal<FlatStr>` text across 32 leaf nodes.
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
    let mut t_toggle = false;

    c.bench_function("reactive_surface_update_32_nodes_flat_text", |b| {
        b.iter(|| {
            frame += 1;
            t_toggle = !t_toggle;
            let s = if t_toggle { "Row AA" } else { "Row BB" };
            text_surface.run_in_runtime(|| {
                for &sig in &text_sigs {
                    sig.set_str(s);
                }
            });
            let changes = text_surface.reconcile(FrameId(frame));
            black_box(changes.effects_union())
        });
    });
}

fn bench_keyed_reorder_and_remount_32_rows(c: &mut Criterion) {
    let keys_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let kh = Rc::clone(&keys_h);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let keys = LocalSignal::new((0..32u32).collect::<Vec<_>>());
        *kh.borrow_mut() = Some(keys);
        Node::new().child(ForKeyed::new(keys, |k| {
            Node::new()
                .style(TypedStyle::new().padding(4.0))
                .child(Text(format!("Row {k}")))
        }))
    });
    surface.reconcile(FrameId(1));
    let keys_sig = keys_h.borrow().expect("keys");
    let fwd: Vec<u32> = (0..32u32).collect();
    let rev: Vec<u32> = (0..32u32).rev().collect();
    let mut is_rev = false;
    let mut frame = 2u64;

    c.bench_function("reactive_surface_keyed_reorder_32_rows", |b| {
        b.iter(|| {
            frame += 1;
            is_rev = !is_rev;
            let next = if is_rev { rev.clone() } else { fwd.clone() };
            surface.run_in_runtime(|| keys_sig.set(next));
            let changes = surface.reconcile(FrameId(frame));
            black_box(changes.effects_union())
        });
    });

    // Remove and re-instantiate 32 rows via `Show`.
    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_h);
    let mut show_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        Node::new().child(Show::new(show, || {
            let mut rows = Vec::with_capacity(32);
            for i in 0..32u32 {
                rows.push(
                    Node::new()
                        .style(TypedStyle::new().padding(4.0))
                        .child(Text(format!("Item {i}"))),
                );
            }
            rows
        }))
    });
    show_surface.reconcile(FrameId(1));
    let show_sig = show_h.borrow().expect("show");

    c.bench_function("reactive_surface_remove_and_reinstantiate_32_rows", |b| {
        b.iter(|| {
            frame += 1;
            show_surface.run_in_runtime(|| show_sig.set(false));
            let c1 = show_surface.reconcile(FrameId(frame)).effects_union();
            frame += 1;
            show_surface.run_in_runtime(|| show_sig.set(true));
            let c2 = show_surface.reconcile(FrameId(frame)).effects_union();
            black_box((c1, c2))
        });
    });
}

fn bench_event_bubble_4_deep(c: &mut Criterion) {
    let leaf_h = Rc::new(RefCell::new(None::<NodeRef>));
    let counter = Rc::new(RefCell::new(0u64));
    let lh = Rc::clone(&leaf_h);
    let c1 = Rc::clone(&counter);
    let c2 = Rc::clone(&counter);
    let c3 = Rc::clone(&counter);
    let c4 = Rc::clone(&counter);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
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
    surface.reconcile(FrameId(1));
    let leaf = surface
        .run_in_runtime(|| leaf_h.borrow().expect("leaf").get())
        .expect("mounted");

    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [10.0f32.to_bits(), 20.0f32.to_bits(), 0, 0, 0, 0] }, InteractionEvent::PointerDown.event_id(), &[]);

    c.bench_function("reactive_surface_event_bubble_4_deep", |b| {
        b.iter(|| {
            let handled = surface.dispatch_events(black_box(batch.as_validated()));
            black_box((handled, *counter.borrow()))
        });
    });
}

fn bench_semantic_token_flip_1000_nodes(c: &mut Criterion) {
    let spec = tw!("bg-card text-card-foreground border border-border");
    let theme_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let tsh = Rc::clone(&theme_sig_h);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme_sig = LocalSignal::new(ThemeValues::light());
        *tsh.borrow_mut() = Some(theme_sig);
        ScopedTheme::new(theme_sig).child(LazyChildren::new(move || {
            let mut container = Node::new();
            for _ in 0..1000usize {
                container = container.child(Node::new().class(spec.clone()));
            }
            container
        }))
    });
    surface.reconcile(FrameId(1));
    let sig = theme_sig_h.borrow().expect("theme sig");
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let mut is_dark = false;
    let mut frame = 2u64;

    c.bench_function("reactive_surface_semantic_token_flip_1000_nodes", |b| {
        b.iter(|| {
            frame += 1;
            is_dark = !is_dark;
            let next = if is_dark { &dark } else { &light };
            surface.run_in_runtime(|| sig.set(next.clone()));
            let changes = surface.reconcile(FrameId(frame));
            black_box(changes.tokens_changed)
        });
    });
}

fn bench_mount_1000_nodes_4_reactive_fast_lanes(c: &mut Criterion) {
    c.bench_function("reactive_surface_mount_1000_nodes_4_reactive_fast_lanes", |b| {
        b.iter(|| {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
                let op = Signal::new(0.75f32);
                let bg = LocalSignal::new(ColorRgba::rgb(12, 34, 56));
                let rad = Signal::new(6.0f32);
                let z = LocalSignal::new(Some(1i32));
                let mut container = Node::new();
                for _ in 0..1000usize {
                    container = container.child(
                        LeafNode::new()
                            .opacity(op)
                            .bg(bg)
                            .border_radius(rad)
                            .z_index(z),
                    );
                }
                container
            });
            let changes = surface.reconcile(FrameId(1));
            black_box(changes.effects_union())
        });
    });

    let sigs_h = Rc::new(RefCell::new(
        None::<(
            Signal<f32>,
            LocalSignal<ColorRgba>,
            Signal<f32>,
            LocalSignal<Option<i32>>,
        )>,
    ));
    let sh = Rc::clone(&sigs_h);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let op = Signal::new(0.75f32);
        let bg = LocalSignal::new(ColorRgba::rgb(12, 34, 56));
        let rad = Signal::new(6.0f32);
        let z = LocalSignal::new(Some(1i32));
        *sh.borrow_mut() = Some((op, bg, rad, z));
        let mut container = Node::new();
        for _ in 0..1000usize {
            container = container.child(
                LeafNode::new()
                    .opacity(op)
                    .bg(bg)
                    .border_radius(rad)
                    .z_index(z),
            );
        }
        container
    });
    surface.reconcile(FrameId(1));
    let (op, bg, rad, z) = sigs_h.borrow().expect("sigs");
    let mut frame = 2u64;
    let mut toggle = false;

    c.bench_function(
        "reactive_surface_update_1000_nodes_4_reactive_fast_lanes",
        |b| {
            b.iter(|| {
                frame += 1;
                toggle = !toggle;
                surface.run_in_runtime(|| {
                    if toggle {
                        op.set(0.5);
                        bg.set(ColorRgba::rgb(90, 80, 70));
                        rad.set(12.0);
                        z.set(Some(4));
                    } else {
                        op.set(0.9);
                        bg.set(ColorRgba::rgb(10, 200, 150));
                        rad.set(20.0);
                        z.set(Some(7));
                    }
                });
                let changes = surface.reconcile(FrameId(frame));
                black_box(changes.effects_union())
            });
        },
    );
}

fn bench_for_filter_toggle_retain(c: &mut Criterion) {
    const TOTAL: u32 = 250;
    let all: Vec<u32> = (0..TOTAL).collect();
    let filtered: Vec<u32> = (0..TOTAL).filter(|i| i % 4 == 0).collect();

    let build_card = |id: u32| {
        Node::new()
            .style(
                TypedStyle::col()
                    .padding(12.0)
                    .gap(4.0)
                    .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b)),
            )
            .child(Text(format!("Project {id}")))
            .child(Text("Catalog description"))
            .child(Node::new().child(Text("tag")))
    };

    // Without retention: filtering disposes ~190 cards (~760 nodes) and remounts them on 'All'.
    let sig_plain = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let sp = Rc::clone(&sig_plain);
    let mut plain_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..TOTAL).collect::<Vec<_>>());
        *sp.borrow_mut() = Some(items);
        Node::new().child(ForKeyed::from_signal(items, build_card))
    });
    plain_surface.reconcile(FrameId(1));
    let items_plain = sig_plain.borrow().expect("plain sig");
    let mut frame_plain = 2u64;

    c.bench_function("for_filter_toggle_250_cards_without_retain", |b| {
        b.iter(|| {
            frame_plain += 1;
            plain_surface.run_in_runtime(|| {
                items_plain.with_mut(|v| {
                    v.clear();
                    v.extend_from_slice(&filtered);
                });
            });
            let c1 = plain_surface.reconcile(FrameId(frame_plain)).effects_union();
            frame_plain += 1;
            plain_surface.run_in_runtime(|| {
                items_plain.with_mut(|v| {
                    v.clear();
                    v.extend_from_slice(&all);
                });
            });
            let c2 = plain_surface.reconcile(FrameId(frame_plain)).effects_union();
            black_box((c1, c2))
        });
    });

    // With retention: filtering parks hidden cards in the inactive switch branch and re-shows
    // them with 0 remounts and 0 heap allocations.
    let sig_ret = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let sr = Rc::clone(&sig_ret);
    let mut ret_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..TOTAL).collect::<Vec<_>>());
        *sr.borrow_mut() = Some(items);
        Node::new().child(ForKeyed::from_signal(items, build_card).retain(
            RetainPolicy::new(TOTAL as usize)
                .max_snapshots(0)
                .memory_pressure(MemoryPressurePolicy::Ignore),
        ))
    });
    ret_surface.reconcile(FrameId(1));
    let items_ret = sig_ret.borrow().expect("ret sig");
    // Warm up one hide+show cycle so scratch buffers reach steady-state capacity.
    ret_surface.run_in_runtime(|| {
        items_ret.with_mut(|v| {
            v.clear();
            v.extend_from_slice(&filtered);
        });
    });
    ret_surface.reconcile(FrameId(2));
    ret_surface.run_in_runtime(|| {
        items_ret.with_mut(|v| {
            v.clear();
            v.extend_from_slice(&all);
        });
    });
    ret_surface.reconcile(FrameId(3));
    let mut frame_ret = 4u64;

    c.bench_function("for_filter_toggle_250_cards_with_retain", |b| {
        b.iter(|| {
            frame_ret += 1;
            ret_surface.run_in_runtime(|| {
                items_ret.with_mut(|v| {
                    v.clear();
                    v.extend_from_slice(&filtered);
                });
            });
            let c1 = ret_surface.reconcile(FrameId(frame_ret)).effects_union();
            frame_ret += 1;
            ret_surface.run_in_runtime(|| {
                items_ret.with_mut(|v| {
                    v.clear();
                    v.extend_from_slice(&all);
                });
            });
            let c2 = ret_surface.reconcile(FrameId(frame_ret)).effects_union();
            black_box((c1, c2))
        });
    });
}

criterion_group!(
    benches,
    bench_mount_32_rows_nv02,
    bench_steady_state_scalar_and_style_updates_32_nodes,
    bench_keyed_reorder_and_remount_32_rows,
    bench_event_bubble_4_deep,
    bench_semantic_token_flip_1000_nodes,
    bench_mount_1000_nodes_4_reactive_fast_lanes,
    bench_for_filter_toggle_retain
);
criterion_main!(benches);
