//! Track 5 & Track 6 benchmarks:
//! - Skia offscreen incremental 1-node repaint on 1,024 visible and 4,096 clipped UI boxes on a
//!   `CpuSkiaSurface` (mutating 1 hover/caret box — exposing Win 2 damage-rect tracking).
//! - End-to-end input-to-frame pipeline (pointer press / scroll -> reactive flush -> `NodeStore`
//!   commit -> layout + `CompositorScene` sync -> Skia replay) with p50/p95/p99 latency and
//!   `CountingAlloc` steady-state allocation counts.

use std::hint::black_box;

use criterion::Criterion;
use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::Signal;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    core_realization_order, FlexDirection, FlexWrap, Interaction, Layout, Overflow, Scroll, Visual,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::prelude::*;

use crate::{measure_latency_and_allocs, LatencyRow};

const VIEWPORT: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

struct SkiaBoxGridFixture {
    store: NodeStore,
    changes: ChangeSet,
    backend: SkiaBackend,
    surface: CpuSkiaSurface,
    hover_box: NodeId,
    tick: u32,
}

impl SkiaBoxGridFixture {
    fn new(box_count: usize, box_w: f32, box_h: f32, clipped_scroll: bool) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let hover_box = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(VIEWPORT.width))
                .height(Length::points(VIEWPORT.height));

            let container = tx.create();
            tx.edit::<Layout>(container)
                .width(Length::points(VIEWPORT.width))
                .height(Length::points(VIEWPORT.height))
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .row_gap(Length::points(2.0))
                .column_gap(Length::points(2.0));
            if clipped_scroll {
                tx.edit::<Scroll>(container);
                tx.edit::<Visual>(container).overflow_y(Overflow::Scroll);
            }

            let mut children = Vec::with_capacity(box_count);
            for i in 0..box_count {
                let b = tx.create();
                tx.edit::<Layout>(b)
                    .width(Length::points(box_w))
                    .height(Length::points(box_h))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(b)
                    .background(Rgba::rgb(
                        30 + ((i * 7) & 63) as u8,
                        41 + ((i * 11) & 63) as u8,
                        59 + ((i * 13) & 63) as u8,
                    ))
                    .border_color(Rgba::rgb(71, 85, 105))
                    .border_width(1.0)
                    .border_radius(4.0);
                children.push(b);
            }
            tx.set_children(container, &children);
            tx.set_children(NodeId::ROOT, &[container]);
            tx.commit_into(&mut changes);
            children[box_count / 4]
        };

        let mut backend = SkiaBackend::new();
        backend.set_viewport(SurfaceId::ROOT, VIEWPORT);
        backend.commit(&store, &changes).expect("initial skia grid commit");

        let mut surface =
            CpuSkiaSurface::new(VIEWPORT.width as u32, VIEWPORT.height as u32).expect("cpu skia");
        surface
            .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
            .expect("initial skia grid render");

        Self {
            store,
            changes,
            backend,
            surface,
            hover_box,
            tick: 0,
        }
    }

    #[inline]
    fn mutate_hover_commit(&mut self) -> usize {
        self.tick = self.tick.wrapping_add(1);
        let active = self.tick.is_multiple_of(2);
        {
            let mut tx = self.store.tx();
            tx.edit::<Visual>(self.hover_box)
                .background(if active {
                    Rgba::rgb(37, 99, 235)
                } else {
                    Rgba::rgb(51, 65, 85)
                })
                .border_color(if active {
                    Rgba::rgb(147, 197, 253)
                } else {
                    Rgba::rgb(71, 85, 105)
                });
            tx.commit_into(&mut self.changes);
        }
        self.backend
            .commit(&self.store, &self.changes)
            .expect("incremental hover commit");
        self.backend.scene().live_op_count()
    }

    #[inline]
    fn mutate_hover_and_replay(&mut self) -> usize {
        let ops = self.mutate_hover_commit();
        self.surface
            .render_scene_cached_with_plugins(self.backend.scene(), 1.0, ColorRgba::BLACK, None)
            .expect("incremental hover replay");
        ops
    }
}

struct E2eInputToFrameFixture {
    reactive: ReactiveSurface,
    backend: SkiaBackend,
    cpu_surface: CpuSkiaSurface,
    press_button: NodeId,
    scroll_node: NodeId,
    ev_buf: EventBatchBuf,
    frame_id: FrameId,
    scroll_y: f32,
}

impl E2eInputToFrameFixture {
    fn new(row_count: usize) -> Self {
        let mut reactive = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let selected = Signal::new(0u32);
            let mut list = Node::new()
                .test_id("e2e-scroll")
                .style(
                    TypedStyle::col()
                        .width_px(VIEWPORT.width)
                        .height_px(VIEWPORT.height)
                        .overflow_y(Overflow::Scroll),
                )
                .with(table_fn(|tx, id| {
                    tx.edit::<Scroll>(id);
                }))
                .child(
                    Node::new()
                        .test_id("e2e-trigger")
                        .style(
                            TypedStyle::new()
                                .width_px(240.0)
                                .height_px(40.0)
                                .bg(ColorRgba::rgb(37, 99, 235))
                                .radius(8.0),
                        )
                        .opacity(move || 0.75 + (selected.get() % 25) as f32 * 0.01)
                        .on_press(move |_| selected.update(|v| *v = v.wrapping_add(1)))
                        .child(Text(move || format!("Selected #{}", selected.get()))),
                );

            let row_style = TypedStyle::row()
                .width_px(1200.0)
                .height_px(28.0)
                .padding_x(12.0)
                .bg(ColorRgba::rgb(30, 41, 59))
                .radius(4.0);
            for i in 0..row_count {
                list = list.child(
                    Node::new()
                        .style(row_style.clone())
                        .child(Text(format!("Feed row {i}"))),
                );
            }
            list
        });

        let _ = reactive.reconcile(FrameId(1));
        let mut backend = SkiaBackend::new();
        backend.set_viewport(SurfaceId::ROOT, VIEWPORT);
        backend
            .commit(reactive.store(), reactive.last_changes())
            .expect("initial e2e skia commit");

        let press_button = reactive
            .store()
            .live_nodes()
            .find(|&id| {
                reactive
                    .store()
                    .try_row::<Interaction>(id)
                    .is_some_and(|i| i.listeners().contains(InteractionEvent::Press))
            })
            .expect("pressable trigger node");
        let scroll_node = reactive
            .store()
            .live_nodes()
            .find(|&id| reactive.store().try_row::<Scroll>(id).is_some())
            .expect("scroll container node");

        let mut cpu_surface =
            CpuSkiaSurface::new(VIEWPORT.width as u32, VIEWPORT.height as u32).expect("cpu skia");
        cpu_surface
            .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
            .expect("initial e2e render");

        Self {
            reactive,
            backend,
            cpu_surface,
            press_button,
            scroll_node,
            ev_buf: EventBatchBuf::with_capacity(4, 0),
            frame_id: FrameId(1),
            scroll_y: 0.0,
        }
    }

    /// Pointer press -> reactive flush -> NodeStore commit -> layout + CompositorScene sync -> Skia replay.
    fn step_pointer_press_to_frame(&mut self) -> usize {
        self.frame_id = self.frame_id.next();
        self.ev_buf.clear();
        self.ev_buf.push_press(
            SurfaceId::ROOT,
            self.press_button,
            TimestampUs(self.frame_id.raw() * 16_000),
            40.0,
            20.0,
        );
        let handled = self.reactive.dispatch_events(self.ev_buf.as_validated());
        assert!(handled, "press event must be handled");
        let _ = self.reactive.reconcile(self.frame_id);
        assert!(
            !self.reactive.last_changes().is_empty(),
            "press reconcile must mutate NodeStore"
        );
        self.backend
            .commit(self.reactive.store(), self.reactive.last_changes())
            .expect("e2e commit");
        self.cpu_surface
            .render_scene_cached_with_plugins(self.backend.scene(), 1.0, ColorRgba::BLACK, None)
            .expect("e2e replay");
        self.backend.scene().live_op_count()
    }

    /// Scroll input -> CompositorScene scroll sync -> Skia replay (cycled across a warmed band
    /// so steady-state allocations reflect replay rather than first-time glyph shaping).
    fn step_scroll_to_frame(&mut self) -> usize {
        self.scroll_y = (self.scroll_y + 24.0) % 480.0;
        let applied = self.backend.set_scroll_offset(
            self.reactive.store(),
            self.scroll_node,
            0.0,
            self.scroll_y,
        );
        black_box(applied);
        self.cpu_surface
            .render_scene_cached_with_plugins(self.backend.scene(), 1.0, ColorRgba::BLACK, None)
            .expect("e2e scroll replay");
        self.backend.scene().live_op_count()
    }
}

pub fn collect_e2e_latency_rows() -> Vec<LatencyRow> {
    let mut e2e = E2eInputToFrameFixture::new(1_000);
    let press_row = measure_latency_and_allocs(
        "e2e press -> reactive -> layout -> skia (2k)",
        8,
        64,
        16,
        |_| {
            black_box(e2e.step_pointer_press_to_frame());
        },
    );
    let scroll_row = measure_latency_and_allocs(
        "e2e scroll -> compositor -> skia replay (2k)",
        24,
        64,
        16,
        |_| {
            black_box(e2e.step_scroll_to_frame());
        },
    );

    let mut skia_1k = SkiaBoxGridFixture::new(1_024, 36.0, 22.0, false);
    let skia_1k_row = measure_latency_and_allocs(
        "skia 1024 visible boxes 1-node repaint",
        8,
        64,
        16,
        |_| {
            black_box(skia_1k.mutate_hover_and_replay());
        },
    );

    vec![press_row, scroll_row, skia_1k_row]
}

pub fn bench_skia_and_e2e(c: &mut Criterion) {
    // Track 5: Skia offscreen incremental 1-node repaint (1,024 visible vs 4,096 clipped boxes).
    let mut grid_1k = SkiaBoxGridFixture::new(1_024, 36.0, 22.0, false);
    let mut grid_4k = SkiaBoxGridFixture::new(4_096, 24.0, 18.0, true);
    for _ in 0..4 {
        black_box(grid_1k.mutate_hover_and_replay());
        black_box(grid_4k.mutate_hover_and_replay());
    }
    let (_, allocs_1k) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(grid_1k.mutate_hover_and_replay());
        }
    });
    let (_, allocs_4k) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(grid_4k.mutate_hover_and_replay());
        }
    });
    eprintln!(
        "scale_skia_repaint/1024_visible_1node_mutate_and_replay: {:.2} allocs/frame ({:.1} B/frame)",
        allocs_1k.allocs as f64 / 16.0,
        allocs_1k.bytes as f64 / 16.0,
    );
    eprintln!(
        "scale_skia_repaint/4096_clipped_1node_mutate_and_replay: {:.2} allocs/frame ({:.1} B/frame)",
        allocs_4k.allocs as f64 / 16.0,
        allocs_4k.bytes as f64 / 16.0,
    );

    let mut g_skia = c.benchmark_group("scale_skia_repaint");
    g_skia.sample_size(20);
    g_skia.bench_function("1024_visible_1node_commit_only", |b| {
        b.iter(|| black_box(grid_1k.mutate_hover_commit()))
    });
    g_skia.bench_function("1024_visible_1node_mutate_and_replay", |b| {
        b.iter(|| black_box(grid_1k.mutate_hover_and_replay()))
    });
    g_skia.bench_function("4096_clipped_1node_mutate_and_replay", |b| {
        b.iter(|| black_box(grid_4k.mutate_hover_and_replay()))
    });
    g_skia.finish();

    // Track 6: End-to-end input-to-frame Criterion group.
    let mut e2e = E2eInputToFrameFixture::new(1_000);
    for _ in 0..4 {
        black_box(e2e.step_pointer_press_to_frame());
        black_box(e2e.step_scroll_to_frame());
    }
    let mut g_e2e = c.benchmark_group("e2e_input_to_frame");
    g_e2e.sample_size(20);
    g_e2e.bench_function("pointer_press_to_skia_2k", |b| {
        b.iter(|| black_box(e2e.step_pointer_press_to_frame()))
    });
    g_e2e.bench_function("scroll_to_skia_2k", |b| {
        b.iter(|| black_box(e2e.step_scroll_to_frame()))
    });
    g_e2e.finish();
}
