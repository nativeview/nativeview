//! Track 1 & Track 2 benchmarks:
//! - 10k / 100k-node 1-node paint mutation + `LaidOutScene::hit_test_where_with_overrides`
//!   (`EpochTransformOverrides`) with active scroll & transform overrides (exposing `StackingPlan`
//!   invalidation & `has_override_mismatch`).
//! - 10k / 100k-node `SurfaceRuntime` 1-node paint mutation + publish with active semantic color
//!   bindings & `FrameTickHook` (exposing `refresh_scroll_containers` & `cascade::collect`).
//! - 10k-node steady-state `NvSceneView` publish / read via `SurfaceRuntime::acquire_scene`.

use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use criterion::Criterion;
use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{ColorRgba, EventSet, FrameId, InteractionEvent, NvSceneView, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_layout::{
    EpochTransformOverrides, HitOverrideSourceId, LaidOutScene, TaffyStoreLayout,
};
use nativeview_store::{
    ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, SemanticColorBindings, SemanticColorSlot,
    TableSlot, Transaction, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::tables::{
    core_realization_order, FlexDirection, Interaction, Layout, Overflow, Scroll, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::measure_allocs;
use nv_runtime::{AppFrame, FrameTickHook, RuntimeApp, RuntimeBuilder, SurfaceRuntime, TickDemand};

use crate::{measure_latency_and_allocs, LatencyRow};

const VIEWPORT: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

struct HitSceneFixture {
    store: NodeStore,
    changes: ChangeSet,
    scene: LaidOutScene<TaffyStoreLayout>,
    target_card: NodeId,
    animated_card: NodeId,
    override_source_id: HitOverrideSourceId,
    override_epoch: u64,
    tick: u32,
}

impl HitSceneFixture {
    fn new(node_count: usize) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let (scroll, target_card, animated_card) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(VIEWPORT.width))
                .height(Length::points(VIEWPORT.height));

            let scroll = tx.create();
            tx.edit::<Layout>(scroll)
                .width(Length::points(320.0))
                .height(Length::points(VIEWPORT.height))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroll);
            tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

            let mut cards = Vec::with_capacity(node_count);
            for i in 0..node_count {
                let card = tx.create();
                tx.edit::<Layout>(card)
                    .width(Length::points(300.0))
                    .height(Length::points(24.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(card)
                    .background(Rgba::rgb((i & 255) as u8, 48, 84))
                    .border_radius(4.0);
                tx.edit::<Interaction>(card)
                    .listeners(EventSet::one(InteractionEvent::Press));
                cards.push(card);
            }
            tx.set_children(scroll, &cards);
            tx.set_children(NodeId::ROOT, &[scroll]);
            tx.commit_into(&mut changes);
            (scroll, cards[0], cards[25.min(cards.len() - 1)])
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(VIEWPORT);
        scene.commit_frame(&store, &changes);
        scene.set_scroll_offset_raw(scroll, 0.0, 480.0);

        let override_source_id = HitOverrideSourceId::next();
        let override_epoch = 1u64;
        let initial_hit = scene.hit_test_where_with_overrides(
            &store,
            80.0,
            130.0,
            EpochTransformOverrides::new(override_source_id, override_epoch, |id, base| {
                if id == animated_card {
                    Some(Transform2D::translate(4.0, 2.0))
                } else {
                    base
                }
            }),
            |_| true,
        );
        assert!(
            initial_hit.is_some(),
            "hit_test fixture ({node_count} nodes) must hit a visible card under scroll+transform"
        );

        Self {
            store,
            changes,
            scene,
            target_card,
            animated_card,
            override_source_id,
            override_epoch,
            tick: 0,
        }
    }

    #[inline]
    fn hit_with_transform_override(&self) -> Option<NodeId> {
        let animated = self.animated_card;
        self.scene.hit_test_where_with_overrides(
            &self.store,
            80.0,
            130.0,
            EpochTransformOverrides::new(self.override_source_id, self.override_epoch, |id, base| {
                if id == animated {
                    Some(Transform2D::translate(4.0, 2.0))
                } else {
                    base
                }
            }),
            |_| true,
        )
    }

    #[inline]
    fn paint_mutate_and_hit(&mut self) -> Option<NodeId> {
        self.tick = self.tick.wrapping_add(1);
        {
            let mut tx = self.store.tx();
            tx.edit::<Visual>(self.target_card)
                .background(Rgba::rgb((self.tick & 255) as u8, 100, 180));
            tx.commit_into(&mut self.changes);
        }
        self.scene.commit_frame(&self.store, &self.changes);
        self.hit_with_transform_override()
    }
}

struct IdleObserveHook;

impl FrameTickHook for IdleObserveHook {
    fn demand(&self) -> TickDemand {
        TickDemand::Idle
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }
}

fn default_palette() -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    colors[0] = ColorRgba::rgb(30, 41, 59);
    colors[1] = ColorRgba::rgb(241, 245, 249);
    colors[2] = ColorRgba::rgb(51, 65, 85);
    colors[3] = ColorRgba::rgb(56, 189, 248);
    colors
}

struct DirectScaleApp {
    store: NodeStore,
    changes: ChangeSet,
    target_card: NodeId,
    pulse: Arc<AtomicU64>,
    applied_pulse: u64,
    initial_rendered: bool,
}

impl DirectScaleApp {
    fn new(
        node_count: usize,
        with_semantic_tokens: bool,
        pulse: Arc<AtomicU64>,
    ) -> (Self, Vec<NodeId>) {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let cards = {
            let mut tx = store.tx();
            if with_semantic_tokens {
                tx.set_root_token_palette(default_palette());
            }
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(VIEWPORT.width))
                .height(Length::points(VIEWPORT.height));

            let scroll = tx.create();
            tx.edit::<Layout>(scroll)
                .width(Length::points(320.0))
                .height(Length::points(VIEWPORT.height))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroll);
            tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

            let mut cards = Vec::with_capacity(node_count);
            for i in 0..node_count {
                let card = tx.create();
                tx.edit::<Layout>(card)
                    .width(Length::points(300.0))
                    .height(Length::points(24.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(card)
                    .background(Rgba::rgb((i & 255) as u8, 48, 84))
                    .border_radius(4.0);
                if with_semantic_tokens {
                    tx.set_semantic_colors(
                        card,
                        SemanticColorBindings {
                            background: SemanticColorSlot::role(0),
                            border_color: SemanticColorSlot::role(2),
                            ..SemanticColorBindings::EMPTY
                        },
                    );
                }
                cards.push(card);
            }
            tx.set_children(scroll, &cards);
            tx.set_children(NodeId::ROOT, &[scroll]);
            tx.commit_into(&mut changes);
            cards
        };

        let target_card = cards[0];
        let app = Self {
            store,
            changes,
            target_card,
            pulse,
            applied_pulse: 0,
            initial_rendered: false,
        };
        (app, cards)
    }
}

impl RuntimeApp for DirectScaleApp {
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn poll_async_work(&mut self) -> bool {
        !self.initial_rendered || self.pulse.load(Ordering::Relaxed) != self.applied_pulse
    }

    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.initial_rendered {
            self.initial_rendered = true;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        let next = self.pulse.load(Ordering::Relaxed);
        if next != self.applied_pulse {
            self.applied_pulse = next;
            let mut tx = self.store.tx();
            tx.edit::<Visual>(self.target_card)
                .background(Rgba::rgb((next & 255) as u8, 96, 192));
            tx.commit_into(&mut self.changes);
            AppFrame::Direct {
                changes: &self.changes,
            }
        } else {
            AppFrame::Clean
        }
    }
}

struct RuntimePublishFixture {
    rt: SurfaceRuntime,
    pulse: Arc<AtomicU64>,
    sampled_nodes: Vec<NodeId>,
    last_frame_id: u64,
}

impl RuntimePublishFixture {
    fn new(node_count: usize, with_semantic_tokens: bool, with_tick_hook: bool) -> Self {
        let pulse = Arc::new(AtomicU64::new(0));
        let (app, cards) = DirectScaleApp::new(node_count, with_semantic_tokens, Arc::clone(&pulse));
        let step = (cards.len() / 100).max(1);
        let sampled_nodes: Vec<NodeId> = cards.iter().step_by(step).take(100).copied().collect();

        let mut builder = RuntimeBuilder::new()
            .surface_id(SurfaceId::ROOT)
            .viewport(VIEWPORT)
            .app(Box::new(app));
        if with_tick_hook {
            builder = builder.tick_hook(Box::new(IdleObserveHook));
        }
        let mut rt = builder.build();
        let initial = rt.tick(0.0).expect("initial scale runtime tick");
        assert!(initial, "initial runtime tick must publish scene");
        let last_frame_id = rt.acquire_scene().expect("initial scene").view().frame_id;
        Self {
            rt,
            pulse,
            sampled_nodes,
            last_frame_id,
        }
    }

    #[inline]
    fn mutate_and_publish(&mut self) -> (u64, u32) {
        self.pulse.fetch_add(1, Ordering::Relaxed);
        let changed = self.rt.tick(0.016).expect("scale paint tick");
        assert!(changed, "paint mutation tick must publish a new scene");
        let guard = self.rt.acquire_scene().expect("acquire published scene");
        let view = guard.view();
        assert!(
            view.frame_id > self.last_frame_id,
            "published frame_id must advance (prev={}, cur={})",
            self.last_frame_id,
            view.frame_id
        );
        self.last_frame_id = view.frame_id;
        let vis_word = read_table_first_word::<Visual>(view, self.sampled_nodes[0]).unwrap_or(0);
        (view.frame_id ^ u64::from(vis_word), view.dirty_count)
    }

    #[inline]
    fn acquire_and_read_100(&self) -> u64 {
        let guard = self.rt.acquire_scene().expect("acquire scene read-only");
        let view = guard.view();
        let mut acc = view.frame_id ^ u64::from(view.table_count);
        if !view.rects.is_null() {
            // SAFETY: `view.rects` has `view.node_capacity` contiguous `NvLayoutRect` entries.
            let rects =
                unsafe { std::slice::from_raw_parts(view.rects, view.node_capacity as usize) };
            for &id in &self.sampled_nodes {
                let idx = id.index();
                if let Some(r) = rects.get(idx) {
                    acc = acc.wrapping_add(r.y.to_bits() as u64);
                }
                if let Some(w) = read_table_first_word::<Visual>(view, id) {
                    acc ^= u64::from(w);
                }
            }
        }
        acc
    }
}

#[inline]
fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view` is borrowed from a live `SceneReadGuard` with `table_count` entries.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

#[inline]
fn read_table_first_word<T: NvTable>(view: &NvSceneView, id: NodeId) -> Option<u32> {
    let tv = find_table(view, T::slot())?;
    let (w, idx) = (tv.words as usize, id.index());
    if w == 0 || tv.rows.is_null() {
        return None;
    }
    if tv.owners.is_null() {
        if idx >= tv.row_count as usize {
            return None;
        }
        // SAFETY: dense table exposes `row_count * w` contiguous `u32` words.
        let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
        return Some(rows[idx * w]);
    }
    let dir_slot = idx >> NV_ROW_INDEX_PAGE_BITS;
    if dir_slot >= tv.row_index_dir_len as usize || tv.row_index_dir.is_null() {
        return None;
    }
    // SAFETY: sparse row-index directory has `row_index_dir_len` entries.
    let dir = unsafe { std::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
    let page = dir[dir_slot];
    if page == NV_ROW_INDEX_NO_PAGE || tv.row_index_pages.is_null() {
        return None;
    }
    let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
    // SAFETY: sparse row-index pages slab has `row_index_page_count * page_len` entries.
    let pages = unsafe {
        std::slice::from_raw_parts(
            tv.row_index_pages,
            tv.row_index_page_count as usize * page_len,
        )
    };
    let row_slot = pages
        .get((page as usize) * page_len + (idx & (page_len - 1)))?
        .checked_sub(1)? as usize;
    if row_slot >= tv.row_count as usize {
        return None;
    }
    // SAFETY: `row_slot < tv.row_count` and `tv.rows` holds `row_count * w` contiguous `u32` words.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(rows[row_slot * w])
}

pub fn measure_10k_publish_and_hit_latency() -> LatencyRow {
    let mut pub_fx = RuntimePublishFixture::new(10_000, true, true);
    let mut hit_fx = HitSceneFixture::new(10_000);
    measure_latency_and_allocs(
        "10k paint -> publish (tokens+hook) -> hit_test",
        8,
        64,
        16,
        |_| {
            black_box(pub_fx.mutate_and_publish());
            black_box(hit_fx.paint_mutate_and_hit());
        },
    )
}

pub fn bench_runtime_and_hit(c: &mut Criterion) {
    // Track 1a: 10k-node hit_test with scroll + transform override (steady vs 1-node paint edit).
    let mut hit_10k = HitSceneFixture::new(10_000);
    for _ in 0..4 {
        black_box(hit_10k.paint_mutate_and_hit());
    }
    let (_, hit_allocs) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(hit_10k.paint_mutate_and_hit());
        }
    });
    eprintln!(
        "scale_hit_10k/paint_mutate_and_hit_with_override: {:.2} allocs/frame ({:.1} B/frame)",
        hit_allocs.allocs as f64 / 16.0,
        hit_allocs.bytes as f64 / 16.0,
    );

    let mut g_hit10 = c.benchmark_group("scale_hit_10k");
    g_hit10.bench_function("steady_hit_with_transform_override", |b| {
        b.iter(|| black_box(hit_10k.hit_with_transform_override()))
    });
    g_hit10.bench_function("paint_mutate_and_hit_with_override", |b| {
        b.iter(|| black_box(hit_10k.paint_mutate_and_hit()))
    });
    g_hit10.finish();

    // Track 1a (100k scale): sample_size(10) so Criterion finishes promptly.
    let mut hit_100k = HitSceneFixture::new(100_000);
    let mut g_hit100 = c.benchmark_group("scale_hit_100k");
    g_hit100.sample_size(10);
    g_hit100.bench_function("steady_hit_with_transform_override", |b| {
        b.iter(|| black_box(hit_100k.hit_with_transform_override()))
    });
    g_hit100.bench_function("paint_mutate_and_hit_with_override", |b| {
        b.iter(|| black_box(hit_100k.paint_mutate_and_hit()))
    });
    g_hit100.finish();

    // Track 1b: 10k & 100k paint mutation + SurfaceRuntime publish with semantic tokens + tick hook.
    let mut pub_10k = RuntimePublishFixture::new(10_000, true, true);
    for _ in 0..4 {
        black_box(pub_10k.mutate_and_publish());
    }
    let (_, pub_allocs) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(pub_10k.mutate_and_publish());
        }
    });
    eprintln!(
        "scale_publish_10k/paint_mutate_tokens_and_hook: {:.2} allocs/frame ({:.1} B/frame)",
        pub_allocs.allocs as f64 / 16.0,
        pub_allocs.bytes as f64 / 16.0,
    );

    let mut g_pub10 = c.benchmark_group("scale_publish_10k");
    g_pub10.bench_function("paint_mutate_tokens_and_hook", |b| {
        b.iter(|| black_box(pub_10k.mutate_and_publish()))
    });
    g_pub10.finish();

    let mut pub_100k = RuntimePublishFixture::new(100_000, true, true);
    let mut g_pub100 = c.benchmark_group("scale_publish_100k");
    g_pub100.sample_size(10);
    g_pub100.bench_function("paint_mutate_tokens_and_hook", |b| {
        b.iter(|| black_box(pub_100k.mutate_and_publish()))
    });
    g_pub100.finish();

    // Track 2: 10k-node repeated NvSceneView publish & read (no tokens / no hook baseline).
    let mut sv_10k = RuntimePublishFixture::new(10_000, false, false);
    for _ in 0..4 {
        black_box(sv_10k.mutate_and_publish());
    }
    let (_, sv_allocs) = measure_allocs(|| {
        for _ in 0..32 {
            black_box(sv_10k.mutate_and_publish());
        }
    });
    eprintln!(
        "scale_scene_view_10k/paint_publish_and_acquire: {:.2} allocs/frame ({:.1} B/frame)",
        sv_allocs.allocs as f64 / 32.0,
        sv_allocs.bytes as f64 / 32.0,
    );

    let mut g_sv = c.benchmark_group("scale_scene_view_10k");
    g_sv.bench_function("paint_publish_and_acquire", |b| {
        b.iter(|| black_box(sv_10k.mutate_and_publish()))
    });
    g_sv.bench_function("acquire_read_100_nodes", |b| {
        b.iter(|| black_box(sv_10k.acquire_and_read_100()))
    });
    g_sv.finish();
}
