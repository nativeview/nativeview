//! Criterion micro-benchmarks for `SurfaceRuntime`: steady-state clean tick, dirty NV02 frame
//! publish, and `scene_acquire`/`scene_release` + `hit_test`.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_abi::{
    FrameId, HostServiceId, InteractionEvent, NvHostEventBatchRef, SceneFact,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
};
use nativeview_tables::tables::{
    ContainerType, FlexDirection, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    TextContent, Visual,
};
use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

struct BenchWindowInsetsApp {
    dispatched: u64,
}

impl RuntimeApp for BenchWindowInsetsApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, _events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        false
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if let Ok(parsed) = NvHostEventBatchRef::parse(batch) {
            for rec in parsed.iter() {
                self.dispatched = self.dispatched.wrapping_add(rec.payload.len() as u64);
            }
            black_box(self.dispatched);
        }
        false
    }
}

#[inline(never)]
fn push_keyboard_insets_once(rt: &SurfaceRuntime, payload: &[u8; 8]) {
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        payload,
    )
    .expect("push keyboard insets");
}

#[inline(never)]
fn push_and_tick_keyboard_insets_once(rt: &mut SurfaceRuntime, payload: &[u8; 8]) -> bool {
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        payload,
    )
    .expect("push keyboard insets");
    rt.tick(1.0 / 120.0).expect("tick 120hz")
}

fn encode_kb(height: f32, duration_ms: u16, flags: u16) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&height.to_le_bytes());
    out[4..6].copy_from_slice(&duration_ms.to_le_bytes());
    out[6..8].copy_from_slice(&flags.to_le_bytes());
    out
}

fn build_tree_and_dirty_deltas(count: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut items = Vec::with_capacity(count);
    {
        let mut tx = store.tx();
        let container = tx.create();
        tx.edit::<Layout>(container)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        for i in 0..count {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(120.0))
                .height(Length::points(24.0));
            tx.edit::<Visual>(item).background(Rgba::rgb(30, 41, 59));
            if i % 4 == 0 {
                tx.edit::<Interaction>(item)
                    .listen(InteractionEvent::Press);
            }
            let lbl = tx.create();
            tx.edit::<TextContent>(lbl).text("Row Item");
            tx.set_children(item, &[lbl]);
            items.push(item);
        }
        tx.set_children(container, &items);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
    }
    let mut enc = WireEncoder::default();
    let mut initial = Vec::new();
    enc.encode(&store, &changes, &mut initial);

    let mut delta_a = Vec::new();
    {
        let mut tx = store.tx();
        for &item in items.iter().step_by(8) {
            tx.edit::<Visual>(item).opacity(0.65);
        }
        tx.commit_into(&mut changes);
    }
    enc.encode(&store, &changes, &mut delta_a);

    let mut delta_b = Vec::new();
    {
        let mut tx = store.tx();
        for &item in items.iter().step_by(8) {
            tx.edit::<Visual>(item).opacity(0.95);
        }
        tx.commit_into(&mut changes);
    }
    enc.encode(&store, &changes, &mut delta_b);

    (initial, delta_a, delta_b)
}

fn bench_runtime(c: &mut Criterion) {
    let (frame, delta_a, delta_b) = build_tree_and_dirty_deltas(200);
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .build();
    rt.submit_nv02(&frame).expect("initial submit");

    let mut group = c.benchmark_group("nv_runtime");
    group.bench_function("clean_tick_and_scene_acquire_400_nodes", |b| {
        b.iter(|| {
            let changed = rt.tick(black_box(1.0 / 60.0)).expect("tick");
            let guard = rt.acquire_scene().expect("acquire");
            black_box((changed, guard.view().frame_id, guard.view().node_capacity));
        });
    });

    let mut toggle = false;
    group.bench_function("dirty_nv02_publish_400_nodes", |b| {
        b.iter(|| {
            toggle = !toggle;
            let payload = if toggle { &delta_a } else { &delta_b };
            rt.submit_nv02(black_box(payload)).expect("dirty submit");
            let guard = rt.acquire_scene().expect("acquire");
            black_box((guard.view().frame_id, guard.view().dirty_count));
        });
    });

    // A host's per-frame fact read: acquire (which resolves and validates the whole table once),
    // walk both per-node columns and read both scalars.
    group.bench_function("scene_facts_read_400_nodes", |b| {
        b.iter(|| {
            let guard = rt.acquire_scene().expect("acquire");
            let facts = guard.facts().expect("valid fact table");
            let hoisted = facts.bytes(SceneFact::TopLayerStates).iter().filter(|&&s| s != 0).count();
            let boxes = facts.bytes(SceneFact::BoxKinds).iter().filter(|&&k| k == 0).count();
            black_box((hoisted, boxes, facts.node(SceneFact::CloseTarget), facts.node(SceneFact::TopmostModal)))
        });
    });

    group.bench_function("hit_test_400_nodes", |b| {
        b.iter(|| {
            let hit = rt.hit_test(black_box(40.0), black_box(36.0)).expect("hit");
            black_box(hit);
        });
    });

    let mut kb_rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 3.0,
        })
        .build();
    kb_rt
        .attach_app(Box::new(BenchWindowInsetsApp { dispatched: 0 }))
        .expect("attach bench insets app");
    let kb_a = encode_kb(260.0, 0, NV_KEYBOARD_INSET_FLAG_VISIBLE as u16);
    let kb_b = encode_kb(292.0, 0, NV_KEYBOARD_INSET_FLAG_VISIBLE as u16);
    push_and_tick_keyboard_insets_once(&mut kb_rt, &kb_a);

    let mut kb_toggle = false;
    group.bench_function("keyboard_insets_120hz_push_coalesce", |b| {
        b.iter(|| {
            kb_toggle = !kb_toggle;
            let payload = if kb_toggle { &kb_a } else { &kb_b };
            push_keyboard_insets_once(&kb_rt, black_box(payload));
        });
    });

    group.bench_function("keyboard_insets_120hz_push_and_tick", |b| {
        b.iter(|| {
            kb_toggle = !kb_toggle;
            let payload = if kb_toggle { &kb_a } else { &kb_b };
            let changed = push_and_tick_keyboard_insets_once(&mut kb_rt, black_box(payload));
            black_box(changed);
        });
    });

    // ABI v9 overlay publication & top-layer hit-test benchmark.
    let (ov_init, ov_a, ov_b) = {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut ov_ids = Vec::new();
        {
            let mut tx = store.tx();
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(120.0))
                .height(Length::points(60.0));
            for i in 0..4u32 {
                let ov = tx.create();
                tx.edit::<Layout>(ov)
                    .width(Length::points(220.0))
                    .height(Length::points(90.0))
                    .inset_left(Length::points(40.0 + i as f32 * 24.0))
                    .inset_top(Length::points(40.0 + i as f32 * 18.0));
                tx.edit::<Overlay>(ov)
                    .layer(if i == 0 {
                        OverlayLayer::Modal
                    } else {
                        OverlayLayer::Popover
                    })
                    .options(if i == 0 {
                        OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM
                    } else {
                        OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS
                    });
                tx.edit::<Interaction>(ov).listen(InteractionEvent::Press);
                ov_ids.push(ov);
            }
            tx.set_children(card, &ov_ids);
            tx.set_children(NodeId::ROOT, &[card]);
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut init = Vec::new();
        enc.encode(&store, &changes, &mut init);
        let mut da = Vec::new();
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(ov_ids[3]).opacity(0.85);
            tx.commit_into(&mut changes);
        }
        enc.encode(&store, &changes, &mut da);
        let mut db = Vec::new();
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(ov_ids[3]).opacity(0.98);
            tx.commit_into(&mut changes);
        }
        enc.encode(&store, &changes, &mut db);
        (init, da, db)
    };
    let mut ov_rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .build();
    ov_rt.submit_nv02(&ov_init).expect("initial overlay submit");
    let mut ov_toggle = false;
    group.bench_function("runtime_publish_overlays", |b| {
        b.iter(|| {
            ov_toggle = !ov_toggle;
            let payload = if ov_toggle { &ov_a } else { &ov_b };
            ov_rt.submit_nv02(black_box(payload)).expect("ov submit");
            let guard = ov_rt.acquire_scene().expect("ov acquire");
            black_box((guard.view().frame_id, guard.view().overlay_count));
        });
    });

    struct IdleBenchHook;
    impl nativeview_engine::FrameTickHook for IdleBenchHook {
        fn is_active(&self) -> bool {
            false
        }
        fn tick(&mut self, _tx: &mut nativeview_store::Transaction<'_>, _dt_s: f32) -> bool {
            false
        }
    }
    let mut idle_rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .tick_hook(Box::new(IdleBenchHook))
        .build();
    group.bench_function("runtime_tick_idle_frame_hook", |b| {
        b.iter(|| {
            black_box(idle_rt.tick(black_box(1.0 / 60.0)).expect("idle tick"));
        });
    });

    // 10k-node tree (100 size-contained panels x 100 leaves): localized 1-leaf width edit.
    let (init_10k, edit_a_10k, edit_b_10k) = {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let target = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(1000.0))
                .height(Length::points(1000.0))
                .flex_direction(FlexDirection::Column);
            let mut panels = Vec::with_capacity(100);
            let mut first_leaf = NodeId::NULL;
            for p in 0..100usize {
                let panel = tx.create();
                tx.edit::<Layout>(panel)
                    .width(Length::points(500.0))
                    .height(Length::points(10.0))
                    .flex_shrink(0.0)
                    .container_type(ContainerType::Size);
                let mut leaves = Vec::with_capacity(100);
                for l in 0..100usize {
                    let leaf = tx.create();
                    tx.edit::<Layout>(leaf)
                        .width(Length::points(4.0))
                        .height(Length::points(8.0))
                        .flex_shrink(0.0);
                    if p == 0 && l == 0 {
                        first_leaf = leaf;
                    }
                    leaves.push(leaf);
                }
                tx.set_children(panel, &leaves);
                panels.push(panel);
            }
            tx.set_children(NodeId::ROOT, &panels);
            tx.commit_into(&mut changes);
            first_leaf
        };
        let mut enc = WireEncoder::default();
        let mut init = Vec::new();
        enc.encode(&store, &changes, &mut init);
        let mut da = Vec::new();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(target).width(Length::points(6.0));
            tx.commit_into(&mut changes);
        }
        enc.encode(&store, &changes, &mut da);
        let mut db = Vec::new();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(target).width(Length::points(4.0));
            tx.commit_into(&mut changes);
        }
        enc.encode(&store, &changes, &mut db);
        (init, da, db)
    };
    let mut rt_10k = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 1000.0,
            height: 1000.0,
            scale_factor: 1.0,
        })
        .build();
    rt_10k.submit_nv02(&init_10k).expect("init 10k");
    let mut toggle_10k = false;
    group.bench_function("localized_1_leaf_layout_edit_10k_nodes", |b| {
        b.iter(|| {
            toggle_10k = !toggle_10k;
            let payload = if toggle_10k { &edit_a_10k } else { &edit_b_10k };
            rt_10k.submit_nv02(black_box(payload)).expect("edit 10k");
            let guard = rt_10k.acquire_scene().expect("acquire 10k");
            black_box((guard.view().frame_id, guard.view().dirty_count, guard.view().moved_count));
        });
    });
    group.finish();
}

criterion_group!(benches, bench_runtime);
criterion_main!(benches);
