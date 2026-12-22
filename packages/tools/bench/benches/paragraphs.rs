//! Criterion micro & macro benchmarks for Option A Multi-Run Inline Attributed `text {}`:
//! 1. `paragraph_compile_1run_vs_10run`: cold compile + 1-run incremental mutation + bytes/node.
//! 2. `paragraph_inline_hover_latency`: end-to-end `hit_test_interaction` + `InteractionTracker` +
//!    `ParagraphStore` lift + `CompositorScene` paint sync on a 1,000-paragraph document.
//! 3. `paragraph_bidi_hit_test`: `CosmicTextEngine::hit_test_paragraph` across 1-line, 20-line
//!    wrapped, and mixed Arabic/Latin BiDi paragraphs.
//! 4. `paragraph_scene_sync_10k`: `SceneDelta::record` + publish on 10,000 nodes (30% multi-run).

use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion, Throughput};
use nativeview_abi::{FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia::{CosmicTextEngine, CursorKind, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{ParagraphStore, TextMeasurer};
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Interaction, Layout, Responsive, TextContent, TextDecoration,
    Typography,
};

fn build_paragraphs_store(count: usize, runs_per_para: usize) -> (NodeStore, ChangeSet, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let mut roots = Vec::with_capacity(count);
    let mut target_para = NodeId::NULL;
    let mut target_leaf = NodeId::NULL;

    for i in 0..count {
        let p = tx.create();
        tx.edit::<Layout>(p).width(Length::points(480.0));
        tx.edit::<Typography>(p).font_size(15.0).color(Rgba::BLACK);
        if runs_per_para <= 1 {
            tx.edit::<TextContent>(p).text("Single run label text");
            if i == count / 2 {
                target_para = p;
                target_leaf = p;
            }
        } else {
            tx.edit::<TextContent>(p).text("");
            let mut kids = Vec::with_capacity(runs_per_para);
            for r in 0..runs_per_para {
                let c = tx.create();
                if r % 3 == 1 {
                    tx.edit::<Typography>(c).font_weight(700);
                } else if r % 3 == 2 {
                    tx.edit::<Accessibility>(c).role(Some(AriaRole::Link));
                    tx.edit::<Interaction>(c).cursor(CursorKind::Pointer).focusable(true);
                    tx.edit::<Typography>(c).color(Rgba::rgb(37, 99, 235));
                }
                tx.edit::<TextContent>(c).text("word ");
                kids.push(c);
                if i == count / 2 && r == runs_per_para / 2 {
                    target_para = p;
                    target_leaf = c;
                }
            }
            tx.set_children(p, &kids);
        }
        roots.push(p);
    }
    tx.set_children(NodeId::ROOT, &roots);
    tx.commit_into(&mut changes);
    (store, changes, target_para, target_leaf)
}

fn bench_paragraph_compile_1run_vs_10run(c: &mut Criterion) {
    let mut group = c.benchmark_group("paragraph_compile_1run_vs_10run");
    group.throughput(Throughput::Elements(1_000));

    for &(label, runs) in &[("1run", 1usize), ("10run", 10usize)] {
        let (store, init_changes, _, _) = build_paragraphs_store(1_000, runs);
        group.bench_with_input(BenchmarkId::new("cold_1000", label), &runs, |b, _| {
            b.iter_batched(
                ParagraphStore::new,
                |mut ps| {
                    ps.sync_changes(&store, &init_changes, nativeview_layout::InheritedText::default(), None, false);
                    black_box((ps.spans().len(), ps.runs_slab().len(), ps.text_slab().len()))
                },
                BatchSize::SmallInput,
            );
        });

        let (mut store_inc, init_inc, _, target_leaf) = build_paragraphs_store(1_000, runs);
        let mut ps = ParagraphStore::new();
        ps.sync_changes(&store_inc, &init_inc, nativeview_layout::InheritedText::default(), None, false);
        let mut delta = ChangeSet::default();
        let mut tick = 0u32;
        let mut s = String::with_capacity(32);

        group.bench_with_input(BenchmarkId::new("incremental_1run", label), &runs, |b, _| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                s.clear();
                let _ = write!(&mut s, "v{tick:06}");
                {
                    let mut tx = store_inc.tx();
                    tx.edit::<TextContent>(target_leaf).text(&s);
                    tx.commit_into(&mut delta);
                }
                ps.sync_changes(&store_inc, &delta, nativeview_layout::InheritedText::default(), None, false);
                black_box(ps.dirty_layout_paragraphs().len())
            });
        });
    }
    group.finish();
}

fn bench_paragraph_inline_hover_latency(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 600.0,
            height: 24_000.0,
            scale_factor: 1.0,
        },
    );

    let (target_para, target_link) = {
        let mut tx = store.tx();
        let mut hover_patch = RowPatch::new();
        hover_patch
            .set(Typography::COLOR, Rgba::rgb(220, 38, 38))
            .set(Typography::TEXT_DECORATION, TextDecoration::UNDERLINE);
        let rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            hover_patch,
        )]);

        let mut paras = Vec::with_capacity(1_000);
        let mut chosen_p = NodeId::NULL;
        let mut chosen_link = NodeId::NULL;
        for i in 0..1_000usize {
            let p = tx.create();
            tx.edit::<Layout>(p).width(Length::points(560.0));
            tx.edit::<Typography>(p).font_size(15.0).color(Rgba::BLACK);
            tx.edit::<TextContent>(p).text("");
            let mut kids = Vec::with_capacity(6);
            for r in 0..6usize {
                let child = tx.create();
                if r == 3 {
                    tx.edit::<Accessibility>(child).role(Some(AriaRole::Link));
                    tx.edit::<Interaction>(child)
                        .cursor(CursorKind::Pointer)
                        .focusable(true);
                    tx.edit::<Responsive>(child).style_rules(Some(&rules));
                    tx.edit::<Typography>(child).color(Rgba::rgb(37, 99, 235));
                    tx.edit::<TextContent>(child).text("docs-link ");
                    if i == 10 {
                        chosen_p = p;
                        chosen_link = child;
                    }
                } else {
                    tx.edit::<TextContent>(child).text("token ");
                }
                kids.push(child);
            }
            tx.set_children(p, &kids);
            paras.push(p);
        }
        tx.set_children(NodeId::ROOT, &paras);
        tx.commit_into(&mut changes);
        (chosen_p, chosen_link)
    };

    backend
        .commit(&store, &changes)
        .expect("commit 1000-paragraph hover doc");
    let bounds = backend
        .inline_node_bounds(&store, target_para, target_link)
        .expect("link bounds");
    let hx = bounds.x + bounds.width * 0.5;
    let hy = bounds.y + bounds.height * 0.5;

    // Warm up caches; every move goes through the core pointer stage.
    let mut out = nativeview_abi::EventBatchBuf::new();
    let mut hover = |backend: &mut SkiaBackend, x: f32, y: f32| {
        out.clear();
        backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, x, y, &mut out).changed
    };
    let _ = hover(&mut backend, hx, hy);
    let _ = hover(&mut backend, 595.0, 2.0);

    let mut group = c.benchmark_group("paragraph_inline_hover_latency");
    group.bench_function("1000_para_hover_toggle", |b| {
        let mut inside = false;
        b.iter(|| {
            inside = !inside;
            let (x, y) = if inside { (hx, hy) } else { (595.0, 2.0) };
            black_box(hover(&mut backend, black_box(x), black_box(y)))
        });
    });
    group.finish();
}

fn bench_paragraph_bidi_hit_test(c: &mut Criterion) {
    let engine = CosmicTextEngine::shared();
    let mut group = c.benchmark_group("paragraph_bidi_hit_test");

    let build_case = |chunks: &[&str], box_w: f32| -> (NodeStore, ParagraphStore, NodeId, f32) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let para = {
            let mut tx = store.tx();
            let p = tx.create();
            let mut kids = Vec::with_capacity(chunks.len());
            for &txt in chunks {
                let c = tx.create();
                tx.edit::<Accessibility>(c).role(Some(AriaRole::Link));
                tx.edit::<Interaction>(c).cursor(CursorKind::Pointer).focusable(true);
                tx.edit::<TextContent>(c).text(txt);
                kids.push(c);
            }
            tx.set_children(NodeId::ROOT, &[p]);
            tx.set_children(p, &kids);
            tx.edit::<Typography>(p).font_size(16.0);
            tx.edit::<TextContent>(p).text("");
            tx.commit_into(&mut changes);
            p
        };
        let mut ps = ParagraphStore::new();
        ps.sync_changes(&store, &changes, nativeview_layout::InheritedText::default(), None, false);
        (store, ps, para, box_w)
    };

    let (s1, ps1, p1, w1) = build_case(&["Hello ", "world ", "link"], 400.0);
    let v1 = ps1.paragraph_view(&s1, p1).expect("v1");
    let _ = engine.hit_test_paragraph(&v1, w1, 50.0, 10.0);
    group.bench_function("1_line_warm", |b| {
        b.iter(|| black_box(engine.hit_test_paragraph(&v1, w1, black_box(50.0), black_box(10.0))));
    });

    let long_chunks: Vec<&str> = (0..40).map(|_| "multi-run wrapped paragraph text ").collect();
    let (s20, ps20, p20, w20) = build_case(&long_chunks, 240.0);
    let v20 = ps20.paragraph_view(&s20, p20).expect("v20");
    let _ = engine.hit_test_paragraph(&v20, w20, 100.0, 220.0);
    group.bench_function("20_line_wrapped_warm", |b| {
        b.iter(|| {
            black_box(engine.hit_test_paragraph(&v20, w20, black_box(100.0), black_box(220.0)))
        });
    });

    let (sb, psb, pb, wb) = build_case(&["See ", "مرحبا بالعالم", " docs"], 400.0);
    let vb = psb.paragraph_view(&sb, pb).expect("vb");
    let _ = engine.hit_test_paragraph(&vb, wb, 65.0, 10.0);
    group.bench_function("mixed_bidi_arabic_latin_warm", |b| {
        b.iter(|| black_box(engine.hit_test_paragraph(&vb, wb, black_box(65.0), black_box(10.0))));
    });

    group.finish();
}

struct SceneSync10kApp {
    store: NodeStore,
    changes: ChangeSet,
    hot_leaves: Vec<NodeId>,
    armed: Arc<AtomicBool>,
    mounted: bool,
    tick: u32,
    tmp: String,
}

impl SceneSync10kApp {
    fn new() -> (Self, Arc<AtomicBool>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let hot_leaves = {
            let mut tx = store.tx();
            let mut roots = Vec::with_capacity(7_600);
            let mut leaves = Vec::with_capacity(16);
            for i in 0..600usize {
                let p = tx.create();
                tx.edit::<Layout>(p).width(Length::points(400.0));
                tx.edit::<TextContent>(p).text("");
                let mut kids = Vec::with_capacity(4);
                for r in 0..4usize {
                    let k = tx.create();
                    tx.edit::<TextContent>(k).text("run ");
                    kids.push(k);
                    if i < 16 && r == 2 {
                        leaves.push(k);
                    }
                }
                tx.set_children(p, &kids);
                roots.push(p);
            }
            for _ in 0..7_000usize {
                let b = tx.create();
                tx.edit::<Layout>(b)
                    .width(Length::points(20.0))
                    .height(Length::points(20.0));
                roots.push(b);
            }
            tx.set_children(NodeId::ROOT, &roots);
            tx.commit_into(&mut changes);
            leaves
        };
        let armed = Arc::new(AtomicBool::new(false));
        (
            Self {
                store,
                changes,
                hot_leaves,
                armed: Arc::clone(&armed),
                mounted: false,
                tick: 0,
                tmp: String::with_capacity(16),
            },
            armed,
        )
    }
}

impl RuntimeApp for SceneSync10kApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.mounted {
            self.mounted = true;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        self.tick = self.tick.wrapping_add(1);
        self.tmp.clear();
        let _ = write!(&mut self.tmp, "t{:05}", self.tick);
        let mut tx = self.store.tx();
        for &leaf in self.hot_leaves.iter().take(10) {
            tx.edit::<TextContent>(leaf).text(&self.tmp);
        }
        tx.commit_into(&mut self.changes);
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn poll_async_work(&mut self) -> bool {
        self.armed.swap(false, Ordering::AcqRel)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

fn bench_paragraph_scene_sync_10k(c: &mut Criterion) {
    // 10,000 live nodes: 600 multi-run paragraphs * 5 nodes (3,000 nodes = 30%) + 7,000 box nodes.
    let (app, armed) = SceneSync10kApp::new();
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 40_000.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.016);

    let mut group = c.benchmark_group("paragraph_scene_sync_10k");
    group.bench_function("10k_nodes_10_dirty_inline_runs", |b| {
        b.iter(|| {
            armed.store(true, Ordering::Release);
            let _ = rt.tick(0.016);
            let guard = rt.acquire_scene().expect("scene");
            let view = guard.view();
            black_box((view.dirty_count, view.paragraph_count, view.paragraph_run_count))
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_paragraph_compile_1run_vs_10run,
    bench_paragraph_inline_hover_latency,
    bench_paragraph_bidi_hit_test,
    bench_paragraph_scene_sync_10k,
);
criterion_main!(benches);
