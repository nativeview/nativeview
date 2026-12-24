//! Headless benchmark & regression test for Slice 2:
//! 3,000-node scene with `:hover` visual `StateRules`, measuring hover transitions and `KeyDown`
//! dispatch latency, `StackingPlan` rebuilds, and publish override behavior.

use std::time::Instant;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, NvEvent, PointerEventInput,
    RawPointerInput, SurfaceId, TimestampUs, ValidatedEvents, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    FlexDirection, FlexWrap, Layout, Overflow, Responsive, Scroll, ScrollAxes, Visual,
};
use nv_runtime::{AppFrame, RuntimeApp, SurfaceRuntime};

struct GridHoverApp {
    store: NodeStore,
    changes: ChangeSet,
    initial_pending: bool,
    key_dirty: bool,
    key_count: u8,
    first_child: NodeId,
}

impl GridHoverApp {
    fn new(count: usize) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::BACKGROUND, Rgba::rgb(0x3B, 0x82, 0xF6));
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            hover_patch,
        )]);

        let mut tx = store.tx();
        tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(1000.0));
        tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(1000.0));
        tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Row);
        tx.set(NodeId::ROOT, Layout::FLEX_WRAP, FlexWrap::Wrap);
        tx.set(NodeId::ROOT, Visual::OVERFLOW_Y, Overflow::Auto);
        tx.set(NodeId::ROOT, Scroll::AXES, ScrollAxes::Vertical);

        let mut first_child = NodeId::ROOT;
        for i in 0..count {
            let n = tx.create();
            if i == 0 {
                first_child = n;
            }
            tx.set(n, Layout::WIDTH, Length::points(20.0));
            tx.set(n, Layout::HEIGHT, Length::points(20.0));
            tx.set(n, Visual::BACKGROUND, Rgba::rgb(0x1E, 0x29, 0x3B));
            tx.set_resource(n, Responsive::STYLE_RULES, Some(&rules));
            tx.append_child(NodeId::ROOT, n);
        }
        tx.commit_into(&mut changes);
        Self {
            store,
            changes,
            initial_pending: true,
            key_dirty: false,
            key_count: 0,
            first_child,
        }
    }
}

impl RuntimeApp for GridHoverApp {
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if events
            .iter()
            .any(|ev| ev.interaction() == Some(InteractionEvent::KeyDown))
        {
            self.key_dirty = true;
            self.key_count = self.key_count.wrapping_add(1);
            return true;
        }
        false
    }

    fn poll_async_work(&mut self) -> bool {
        self.initial_pending || self.key_dirty
    }

    fn render_frame(&mut self, _frame: FrameId) -> AppFrame<'_> {
        if self.initial_pending {
            self.initial_pending = false;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        if self.key_dirty {
            self.key_dirty = false;
            let mut tx = self.store.tx();
            tx.set(
                self.first_child,
                Visual::BACKGROUND,
                Rgba::rgb(0x1E, 0x29, self.key_count),
            );
            tx.commit_into(&mut self.changes);
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        AppFrame::Clean
    }
}

#[test]
fn bench_hover_and_keydown_3000_nodes() {
    const N: usize = 3_000;
    const HOVER_ITERS: usize = 200;
    const KEY_ITERS: usize = 200;

    let mut rt = SurfaceRuntime::new(
        SurfaceId::ROOT,
        Viewport {
            width: 1000.0,
            height: 1000.0,
            scale_factor: 1.0,
        },
    );
    rt.attach_app(Box::new(GridHoverApp::new(N))).expect("attach");
    let _ = rt.tick(0.016).expect("initial tick");

    // Warm up one hover so caches/scratch are primed.
    let mut batch = EventBatchBuf::new();
    batch.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(1_000),
        event: InteractionEvent::PointerMove,
        x: 10.0,
        y: 10.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let _ = rt.dispatch_events(batch.as_validated()).expect("warm hover");
    let _ = rt.tick(0.016).expect("warm tick");

    let (stacking_before_hover, full_before_hover, _) =
        rt.debug_hotpath_counters().expect("counters");
    let t_hover = Instant::now();
    for i in 0..HOVER_ITERS {
        let col = (i % 50) as f32;
        let row = ((i / 50) % 20) as f32;
        batch.clear();
        batch.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(2_000 + (i as u64) * 16_000),
            event: InteractionEvent::PointerMove,
            x: col * 20.0 + 10.0,
            y: row * 20.0 + 10.0,
            pointer_id: 1,
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::EMPTY,
        });
        let _ = rt.dispatch_events(batch.as_validated()).expect("hover");
        let _ = rt.tick(0.016).expect("hover tick");
    }
    let hover_elapsed = t_hover.elapsed();
    let (stacking_after_hover, full_after_hover, inter_before_key) =
        rt.debug_hotpath_counters().expect("counters");

    // Now benchmark 200 KeyDown events + ticks.
    let t_key = Instant::now();
    for i in 0..KEY_ITERS {
        batch.clear();
        let ev = NvEvent::pointer(PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(5_000_000 + (i as u64) * 16_000),
            InteractionEvent::KeyDown,
            0.0,
            0.0,
        ));
        let _ = batch.try_push_raw(ev, &[]);
        let _ = rt.dispatch_events(batch.as_validated()).expect("keydown");
        let _ = rt.tick(0.016).expect("key tick");
    }
    let key_elapsed = t_key.elapsed();
    let (stacking_after_key, full_after_key, inter_after_key) =
        rt.debug_hotpath_counters().expect("counters");

    eprintln!(
        "[bench:slice2] 3000-node scene: hover({HOVER_ITERS}x)={:.2}ms ({:.1}us/hover, stacking_rebuilds={}, apply_full={}), keydown({KEY_ITERS}x)={:.2}ms ({:.1}us/key, stacking_rebuilds={}, apply_full={}, inter_epoch_delta={})",
        hover_elapsed.as_secs_f64() * 1000.0,
        hover_elapsed.as_secs_f64() * 1_000_000.0 / HOVER_ITERS as f64,
        stacking_after_hover - stacking_before_hover,
        full_after_hover - full_before_hover,
        key_elapsed.as_secs_f64() * 1000.0,
        key_elapsed.as_secs_f64() * 1_000_000.0 / KEY_ITERS as f64,
        stacking_after_key - stacking_after_hover,
        full_after_key - full_after_hover,
        inter_after_key - inter_before_key,
    );

    assert_eq!(
        stacking_after_hover - stacking_before_hover,
        0,
        "simple visual :hover must cause 0 StackingPlan rebuilds"
    );
    assert_eq!(
        full_after_hover - full_before_hover,
        0,
        "simple visual :hover must cause 0 apply_full calls"
    );
    assert_eq!(
        stacking_after_key - stacking_after_hover,
        0,
        "KeyDown must cause 0 StackingPlan rebuilds"
    );
    assert_eq!(
        full_after_key - full_after_hover,
        0,
        "KeyDown must cause 0 apply_full calls"
    );
    assert_eq!(
        inter_after_key - inter_before_key,
        0,
        "KeyDown must not bump interaction_epoch"
    );
}
