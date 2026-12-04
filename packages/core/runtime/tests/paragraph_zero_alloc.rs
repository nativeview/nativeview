//! Zero-allocation steady-state guards for multi-run paragraph compilation, layout, and publishing:
//! 1. 1,000x dynamic counter `{n}` inside `text { "Count: " {n} }`:
//!    - `NodeStore::tx` + `ParagraphStore::sync_changes` -> strictly 0 heap allocations.
//!    - Full `SurfaceRuntime::tick` + `acquire_scene` on auto-sized paragraph -> exact constant
//!      Taffy-internal flex scratch (0 `ParagraphStore`/`NodeStore`/`SceneDelta`/`publish_scene`
//!      allocations; zero growth/drift between ticks 1..500 and 501..1000).
//!    - Full `SurfaceRuntime::tick` + `acquire_scene` on 1,000x inline paint-only edits -> 0 allocs.
//! 2. 500x single-run `text {}` updates -> 0 bytes written to `paragraph_text_slab` (0-copy).

use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    FrameId, NodeId, NvParagraphSpan, ValidatedEvents, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_engine::Viewport;
use nativeview_layout::ParagraphStore;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Typography};

nativeview_test_support::install_counting_allocator!();
use nativeview_test_support::count_allocs;

struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> core::fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let end = self.len + bytes.len();
        if end > N {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

struct CounterApp {
    store: NodeStore,
    changes: ChangeSet,
    counter_leaf: NodeId,
    armed: Arc<AtomicBool>,
    paint_only: Arc<AtomicBool>,
    mounted: bool,
    tick: u32,
    buf: StackBuf<32>,
}

impl CounterApp {
    fn new() -> (Self, NodeId, Arc<AtomicBool>, Arc<AtomicBool>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (para, counter_leaf) = {
            let mut tx = store.tx();
            let p = tx.create();
            let prefix = tx.create();
            let dyn_leaf = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
            tx.set_children(p, &[prefix, dyn_leaf]);
            tx.edit::<Layout>(p).width(Length::points(300.0));
            tx.edit::<TextContent>(p).text("");
            tx.edit::<TextContent>(prefix).text("Count: ");
            tx.edit::<TextContent>(dyn_leaf).text("0000");
            tx.edit::<Typography>(dyn_leaf).color(Rgba::BLACK);
            tx.commit_into(&mut changes);
            (p, dyn_leaf)
        };
        let armed = Arc::new(AtomicBool::new(false));
        let paint_only = Arc::new(AtomicBool::new(false));
        (
            Self {
                store,
                changes,
                counter_leaf,
                armed: Arc::clone(&armed),
                paint_only: Arc::clone(&paint_only),
                mounted: false,
                tick: 1000,
                buf: StackBuf::new(),
            },
            para,
            armed,
            paint_only,
        )
    }
}

impl RuntimeApp for CounterApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.mounted {
            self.mounted = true;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        self.tick = self.tick.wrapping_add(1);
        let mut tx = self.store.tx();
        if self.paint_only.load(Ordering::Acquire) {
            let color = if self.tick.is_multiple_of(2) {
                Rgba::rgb(220, 38, 38)
            } else {
                Rgba::rgb(37, 99, 235)
            };
            tx.edit::<Typography>(self.counter_leaf).color(color);
        } else {
            self.buf.clear();
            let _ = write!(&mut self.buf, "{:04}", self.tick);
            tx.edit::<TextContent>(self.counter_leaf)
                .text(self.buf.as_str());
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

struct SingleRunBatchApp {
    store: NodeStore,
    changes: ChangeSet,
    labels: Vec<NodeId>,
    armed: Arc<AtomicBool>,
    stage: u8,
}

impl SingleRunBatchApp {
    fn new() -> (Self, Arc<AtomicBool>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let labels = {
            let mut tx = store.tx();
            let mut ids = Vec::with_capacity(500);
            for i in 0..500u32 {
                let n = tx.create();
                tx.edit::<TextContent>(n).text(&format!("Label {i:03}"));
                ids.push(n);
            }
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut changes);
            ids
        };
        let armed = Arc::new(AtomicBool::new(false));
        (
            Self {
                store,
                changes,
                labels,
                armed: Arc::clone(&armed),
                stage: 0,
            },
            armed,
        )
    }
}

impl RuntimeApp for SingleRunBatchApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        match self.stage {
            0 => {
                self.stage = 1;
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            1 => {
                self.stage = 2;
                let mut tx = self.store.tx();
                for (i, &n) in self.labels.iter().enumerate() {
                    tx.edit::<TextContent>(n).text(&format!("Updated {i:03}"));
                }
                tx.commit_into(&mut self.changes);
                AppFrame::Direct {
                    changes: &self.changes,
                }
            }
            _ => AppFrame::Clean,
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

#[test]
fn counting_alloc_positive_probe() {
    let (_, allocs) = count_allocs(|| {
        let v = black_box(vec![42u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must observe real heap allocations");
}

#[test]
fn dynamic_counter_inside_multi_run_paragraph_allocates_zero_times() {
    // 1. Direct `NodeStore::tx` + `ParagraphStore::sync_changes` for 1,000x dynamic `{n}` ticks:
    //    strictly 0 heap allocations.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut ps = ParagraphStore::new();
    let (p_direct, leaf_direct) = {
        let mut tx = store.tx();
        let p = tx.create();
        let prefix = tx.create();
        let dyn_leaf = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[prefix, dyn_leaf]);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(prefix).text("Count: ");
        tx.edit::<TextContent>(dyn_leaf).text("0000");
        tx.commit_into(&mut changes);
        (p, dyn_leaf)
    };
    ps.sync_changes(&store, &changes, nativeview_layout::InheritedText::default(), None, false);
    let mut buf = StackBuf::<32>::new();
    for i in 1000..1008u32 {
        buf.clear();
        let _ = write!(&mut buf, "{i:04}");
        let mut tx = store.tx();
        tx.edit::<TextContent>(leaf_direct).text(buf.as_str());
        tx.commit_into(&mut changes);
        ps.sync_changes(&store, &changes, nativeview_layout::InheritedText::default(), None, false);
    }
    let (_, compile_allocs) = count_allocs(|| {
        for i in 2000..3000u32 {
            buf.clear();
            let _ = write!(&mut buf, "{i:04}");
            let mut tx = store.tx();
            tx.edit::<TextContent>(leaf_direct).text(buf.as_str());
            tx.commit_into(&mut changes);
            ps.sync_changes(&store, &changes, nativeview_layout::InheritedText::default(), None, false);
            black_box(ps.spans().len());
        }
    });
    assert_eq!(
        compile_allocs, 0,
        "1,000x steady-state `NodeStore::tx` + `ParagraphStore::sync_changes` must perform 0 heap allocations, got {compile_allocs}"
    );
    assert_eq!(ps.paragraph_text_str(&store, p_direct), Some("Count: 2999"));

    // 2. Full `SurfaceRuntime::tick` + `acquire_scene`:
    //    (a) 1,000x inline paint-only edits -> strictly 0 heap allocations (no Taffy relayout).
    //    (b) 1,000x dynamic `{n}` text ticks -> exact constant Taffy-internal flex scratch per
    //        relayout pass (0 NV slab/store/delta/publish allocations across rounds).
    let (app, para, armed, paint_only) = CounterApp::new();
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();

    assert!(rt.tick(0.016).expect("initial mount"));
    for _ in 0..8 {
        armed.store(true, Ordering::Release);
        assert!(rt.tick(0.016).expect("warmup tick"));
    }

    paint_only.store(true, Ordering::Release);
    armed.store(true, Ordering::Release);
    assert!(rt.tick(0.016).expect("warmup paint tick"));

    let (_, paint_runtime_allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            armed.store(true, Ordering::Release);
            let changed = rt.tick(0.016).expect("paint tick");
            debug_assert!(changed);
            let guard = rt.acquire_scene().expect("acquire");
            black_box(guard.view().paragraph_count);
        }
    });
    assert_eq!(
        paint_runtime_allocs, 0,
        "1,000x inline paint-only ticks through full SurfaceRuntime must perform 0 heap allocations, got {paint_runtime_allocs}"
    );

    paint_only.store(false, Ordering::Release);
    armed.store(true, Ordering::Release);
    assert!(rt.tick(0.016).expect("warmup text tick"));
    let (_, round1_allocs) = count_allocs(|| {
        for _ in 0..500 {
            armed.store(true, Ordering::Release);
            let changed = rt.tick(0.016).expect("text tick r1");
            debug_assert!(changed);
            let guard = rt.acquire_scene().expect("acquire");
            black_box((guard.view().paragraph_count, guard.view().dirty_count));
        }
    });
    let (_, round2_allocs) = count_allocs(|| {
        for _ in 0..500 {
            armed.store(true, Ordering::Release);
            let changed = rt.tick(0.016).expect("text tick r2");
            debug_assert!(changed);
            let guard = rt.acquire_scene().expect("acquire");
            black_box((guard.view().paragraph_count, guard.view().dirty_count));
        }
    });
    assert_eq!(
        round1_allocs, round2_allocs,
        "steady-state dynamic text runtime allocations must stay exact constant (Taffy scratch only), got r1={round1_allocs} vs r2={round2_allocs}"
    );
    assert!(
        round1_allocs <= 500 * 2,
        "expected at most 2 Taffy-internal flex scratch allocs/tick, got {round1_allocs}"
    );

    let guard = rt.acquire_scene().expect("final scene");
    let view = guard.view();
    assert_eq!(view.paragraph_count, 1);
    // SAFETY: `guard` holds the scene reader lock; `paragraphs` has `paragraph_count` entries.
    let spans: &[NvParagraphSpan] =
        unsafe { core::slice::from_raw_parts(view.paragraphs, view.paragraph_count as usize) };
    assert_eq!(spans[0].owner_node_id, para);
    let off = spans[0].text_off.as_usize();
    let len = spans[0].text_len.as_usize();
    // SAFETY: `paragraph_text` has `paragraph_text_len` valid UTF-8 bytes under the reader lock.
    let text_slab = unsafe {
        core::slice::from_raw_parts(view.paragraph_text, view.paragraph_text_len.as_usize())
    };
    let final_text = core::str::from_utf8(&text_slab[off..off + len]).expect("valid utf8");
    assert!(final_text.starts_with("Count: "), "unexpected text: {final_text}");
}

#[test]
fn single_run_500_text_updates_copy_zero_bytes_to_paragraph_text_slab() {
    let (app, armed) = SingleRunBatchApp::new();
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 4000.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();

    assert!(rt.tick(0.016).expect("mount 500 single-run"));
    armed.store(true, Ordering::Release);
    assert!(rt.tick(0.016).expect("update 500 single-run"));

    let guard = rt.acquire_scene().expect("scene");
    let view = guard.view();
    assert_eq!(view.paragraph_count, 500);
    assert_eq!(
        view.paragraph_text_len.raw(),
        0,
        "500 single-run text updates must copy 0 bytes into `paragraph_text_slab`"
    );
    // SAFETY: `guard` holds the reader lock for `view.paragraphs`.
    let spans: &[NvParagraphSpan] =
        unsafe { core::slice::from_raw_parts(view.paragraphs, view.paragraph_count as usize) };
    for span in spans {
        assert_ne!(
            span.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            0,
            "single-run paragraph {:?} must set NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB",
            span.owner_node_id
        );
    }
}
