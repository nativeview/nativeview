//! Integration tests for Wave 1D `nativeview-runtime` concentric corner publishing:
//! - Initial `NvSceneView` `Visual::BORDER_SHAPE` synthesis for `CornerRadiusMode::Concentric`.
//! - O(|changed|) incremental delta updates on `NV_EVENT_WINDOW_DISPLAY_CORNERS` host push events,
//!   paint-only ancestor `border_radius` edits, hovered ancestor `:hover` state rules, and
//!   multi-pass `LayoutEvent::Layout` feedback where Pass 1 is paint-only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::table::NvTableView;
use nativeview_abi::{
    DisplayCornerRadii, EventBatchBuf, EventFlags, EventSet, FrameId, HostServiceId,
    InteractionEvent, LayoutEvent, NodeId, NvSceneView, RawPointerInput, SurfaceId, TimestampUs,
    ValidatedEvents, NV_EVENT_WINDOW_DISPLAY_CORNERS, NV_POINTER_TYPE_MOUSE, NV_SERVICE_WINDOW,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{
    ChangeSet, FlatResource, Length, NodeStore, NvTable, ResourceId, Rgba, RowPatch, TableSlot,
    Transaction, ValidatedWords,
};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, RectShape};
use nativeview_tables::tables::{
    CornerRadiusMode, FlexDirection, Interaction, Layout, Responsive, Visual,
    register_core_tables,
};
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SceneReadGuard, SurfaceRuntime};

fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view.tables` is valid for `table_count` entries under the active read guard.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

fn read_visual_words(view: &NvSceneView, id: NodeId) -> Option<&[u32]> {
    let tv = find_table(view, Visual::slot())?;
    let w = tv.words as usize;
    let idx = id.index();
    if idx >= tv.row_count as usize || tv.rows.is_null() {
        return None;
    }
    // SAFETY: dense `Visual` table holds `row_count * words` contiguous `u32` words.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(&rows[idx * w..(idx + 1) * w])
}

fn read_visual_dirty_owners(view: &NvSceneView) -> Vec<NodeId> {
    let Some(tv) = find_table(view, Visual::slot()) else { return Vec::new() };
    if tv.dirty_count == 0 || tv.dirty_owners.is_null() {
        return Vec::new();
    }
    // SAFETY: `dirty_owners` holds `dirty_count` valid `NodeId`s for the read guard's lifetime.
    unsafe { std::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) }.to_vec()
}

fn read_published_rect_shape(g: &SceneReadGuard<'_>, id: NodeId) -> Option<RectShape> {
    let vis = read_visual_words(g.view(), id)?;
    let rid = Visual::BORDER_SHAPE.get(vis);
    if rid.is_none() {
        return None;
    }
    let (_kind, bytes) = g.resource_payload(ResourceId(rid.0))?;
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| u32::from_le_bytes(c))
        .collect();
    let validated = ValidatedWords::<BoxShapeRes>::try_new(&words)?;
    let shape = BoxShapeRes::view(validated).to_owned();
    match shape {
        BoxShape::Rect { corners } => Some(RectShape { insets: None, corners }),
        _ => None,
    }
}

struct WireSession {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl WireSession {
    fn new(w: f32, h: f32) -> Self {
        register_core_tables();
        Self {
            rt: RuntimeBuilder::new()
                .viewport(Viewport { width: w, height: h, scale_factor: 1.0 })
                .build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit_nv02");
        r
    }
}

#[test]
fn concentric_publishes_and_updates_incrementally_on_display_corners_and_ancestor_radius() {
    let mut s = WireSession::new(300.0, 300.0);
    let (screen_card, outer, inner) = s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(10.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(10.0));

        // Direct child of root: inherits display corners with 10px inset on all 4 edges.
        let screen_card = tx.create();
        tx.edit::<Layout>(screen_card)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(screen_card).corner_radius_mode(CornerRadiusMode::Concentric);

        // Nested explicit card (r=24, p=8) -> concentric inner card (r=16).
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(160.0))
            .height(Length::points(100.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).border_radius(24.0);

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Concentric);

        tx.set_children(outer, &[inner]);
        tx.set_children(screen_card, &[outer]);
        tx.set_children(NodeId::ROOT, &[screen_card]);
        (screen_card, outer, inner)
    });

    // Frame 1: display corners are ZERO -> screen_card = [0; 4], inner = [16; 4].
    {
        let g = s.rt.acquire_scene().expect("acquire frame 1");
        let sc = read_published_rect_shape(&g, screen_card).expect("screen_card shape");
        assert_eq!(sc.corners.map(|c| c.radius.px), [0.0; 4]);
        let ic = read_published_rect_shape(&g, inner).expect("inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [16.0; 4]);
    }

    // Frame 2: dispatch NV_EVENT_WINDOW_DISPLAY_CORNERS (38px continuous squircle).
    let dc = DisplayCornerRadii::uniform(38.0, true);
    s.rt.push_host_event(
        HostServiceId(NV_SERVICE_WINDOW),
        NV_EVENT_WINDOW_DISPLAY_CORNERS,
        &dc.to_le_bytes(),
    )
    .expect("push_host_event");
    let out = s.rt.tick_ex(0.016, 16).expect("tick display corners");
    assert!(out.changed, "display corner update must publish a new frame");
    {
        let g = s.rt.acquire_scene().expect("acquire frame 2");
        let dirty = read_visual_dirty_owners(g.view());
        assert!(dirty.contains(&screen_card), "screen_card must be dirty: {dirty:?}");
        assert!(!dirty.contains(&inner), "inner under explicit outer must stay clean: {dirty:?}");
        let sc = read_published_rect_shape(&g, screen_card).expect("screen_card updated");
        assert_eq!(sc.corners.map(|c| c.radius.px), [28.0; 4]);
        assert_eq!(sc.corners.map(|c| c.kind), [CornerKind::Squircle; 4]);
    }

    // Frame 3: paint-only ancestor radius edit on `outer` (24 -> 32) incrementally updates `inner`.
    s.commit(|tx| {
        tx.edit::<Visual>(outer).border_radius(32.0);
    });
    {
        let g = s.rt.acquire_scene().expect("acquire frame 3");
        let dirty = read_visual_dirty_owners(g.view());
        assert!(dirty.contains(&inner), "inner must be dirty after outer radius edit: {dirty:?}");
        assert!(!dirty.contains(&screen_card), "screen_card must stay clean: {dirty:?}");
        let ic = read_published_rect_shape(&g, inner).expect("inner updated");
        assert_eq!(ic.corners.map(|c| c.radius.px), [24.0; 4]);
    }
}

#[test]
fn hovered_ancestor_radius_state_rule_updates_concentric_child_in_published_scene() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let inner = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(160.0))
            .height(Length::points(100.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).background(Rgba::WHITE).border_radius(16.0);
        tx.edit::<Interaction>(outer).listen(InteractionEvent::Press);
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::BORDER_RADIUS, 32.0);
        tx.set_resource(
            outer,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hover_patch,
            )])),
        );

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Concentric);

        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        inner
    };

    struct HoverConcentricApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
    }

    impl RuntimeApp for HoverConcentricApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if !self.dirty {
                return AppFrame::Clean;
            }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }

        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }

        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 })
        .build();
    rt.attach_app(Box::new(HoverConcentricApp { store, changes, dirty: true }))
        .expect("attach_app");
    let init = rt.tick_ex(0.016, 0).expect("initial tick");
    assert!(init.changed, "initial mount must publish a frame");

    {
        let g = rt.acquire_scene().expect("acquire initial frame");
        let ic = read_published_rect_shape(&g, inner).expect("initial inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [8.0; 4]);
    }

    // Hover `outer` directly inside its top flat padding band (x=80, y=4): `:hover` widens radius 16 -> 32.
    let mut evs = EventBatchBuf::new();
    evs.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerMove,
        x: 80.0,
        y: 4.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    assert!(
        rt.dispatch_events_with_outcome(evs.as_validated())
            .expect("hover enter")
            .scene_dirty,
    );
    let out = rt.tick_ex(0.016, 16).expect("tick hover enter");
    assert!(out.changed, "hover radius change must publish a new frame");
    {
        let g = rt.acquire_scene().expect("acquire hover frame");
        let dirty = read_visual_dirty_owners(g.view());
        assert!(dirty.contains(&inner), "inner must be dirty after ancestor :hover: {dirty:?}");
        let ic = read_published_rect_shape(&g, inner).expect("hovered inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [24.0; 4]);
    }

    // Pointer leaves `outer`: radius reverts 32 -> 16 and `inner` reverts 24 -> 8.
    evs.clear();
    evs.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: 250.0,
        y: 250.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    assert!(
        rt.dispatch_events_with_outcome(evs.as_validated())
            .expect("hover leave")
            .scene_dirty,
    );
    let out = rt.tick_ex(0.016, 32).expect("tick hover leave");
    assert!(out.changed, "hover leave must publish a new frame");
    {
        let g = rt.acquire_scene().expect("acquire unhovered frame");
        let dirty = read_visual_dirty_owners(g.view());
        assert!(dirty.contains(&inner), "inner must be dirty after ancestor hover leave: {dirty:?}");
        let ic = read_published_rect_shape(&g, inner).expect("reverted inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [8.0; 4]);
    }
}

#[test]
fn multi_pass_layout_feedback_preserves_pass0_concentric_updates() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner, observer, badge, trigger) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Column);

        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(160.0))
            .height(Length::points(100.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).border_radius(24.0);

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Concentric);

        let observer = tx.create();
        tx.edit::<Layout>(observer)
            .width(Length::percent(100.0))
            .height(Length::points(20.0))
            .listeners(EventSet::one(LayoutEvent::Layout));

        let badge = tx.create();
        tx.edit::<Layout>(badge)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(badge).opacity(1.0);

        let trigger = tx.create();
        tx.edit::<Layout>(trigger)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Interaction>(trigger).listen(InteractionEvent::PointerDown);

        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer, observer, badge, trigger]);
        tx.commit_into(&mut changes);
        (outer, inner, observer, badge, trigger)
    };

    struct MultiPassConcentricApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
        phase: u8,
        outer: NodeId,
        observer: NodeId,
        badge: NodeId,
        trigger: NodeId,
        renders: Arc<AtomicUsize>,
    }

    impl RuntimeApp for MultiPassConcentricApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if !self.dirty {
                return AppFrame::Clean;
            }
            self.dirty = false;
            self.renders.fetch_add(1, Ordering::Relaxed);
            AppFrame::Direct { changes: &self.changes }
        }

        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut dirtied = false;
            for ev in events.iter() {
                if ev.layout_event() == Some(LayoutEvent::Layout) && !ev.is_viewport() {
                    if ev.node() == self.observer && self.phase == 1 {
                        // Paint-only Pass 1 feedback: does NOT touch `outer` or `inner`.
                        self.phase = 2;
                        let mut tx = self.store.tx();
                        tx.edit::<Visual>(self.badge).opacity(0.5);
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        dirtied = true;
                    }
                } else if ev.node() == self.trigger && self.phase == 0 {
                    // Arm Pass 0: change `outer` radius (24 -> 32) and resize `observer` so Pass 0
                    // emits `LayoutEvent::Layout` and triggers paint-only Pass 1.
                    self.phase = 1;
                    let mut tx = self.store.tx();
                    tx.edit::<Visual>(self.outer).border_radius(32.0);
                    tx.edit::<Layout>(self.observer).height(Length::points(36.0));
                    tx.commit_into(&mut self.changes);
                    self.dirty = true;
                    dirtied = true;
                }
            }
            dirtied
        }

        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let renders = Arc::new(AtomicUsize::new(0));
    let app = MultiPassConcentricApp {
        store,
        changes,
        dirty: true,
        phase: 0,
        outer,
        observer,
        badge,
        trigger,
        renders: Arc::clone(&renders),
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();

    // Frame 1: initial mount settles `inner` at [16.0; 4].
    let out1 = rt.tick_ex(0.016, 16).expect("frame 1");
    assert!(out1.changed);
    assert_eq!(renders.load(Ordering::Relaxed), 1);
    {
        let g = rt.acquire_scene().expect("acquire frame 1");
        let ic = read_published_rect_shape(&g, inner).expect("frame 1 inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [16.0; 4]);
    }

    // Click `trigger` at (20, 150) to trigger Frame 2 Pass 0 (concentric + layout) -> Pass 1 (paint-only).
    let mut evs = EventBatchBuf::new();
    evs.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerDown,
        x: 20.0,
        y: 150.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let _ = rt.dispatch_events_with_outcome(evs.as_validated()).expect("pointer down");

    let out2 = rt.tick_ex(0.016, 32).expect("frame 2 multi-pass tick");
    assert!(out2.changed);
    assert_eq!(
        renders.load(Ordering::Relaxed),
        3,
        "expected 1 mount render + 2 same-frame feedback passes",
    );
    {
        let g = rt.acquire_scene().expect("acquire frame 2");
        let dirty = read_visual_dirty_owners(g.view());
        assert!(
            dirty.contains(&inner),
            "Pass 0 concentric change must survive paint-only Pass 1: {dirty:?}",
        );
        assert!(dirty.contains(&badge), "Pass 1 badge opacity edit must be dirty: {dirty:?}");
        let ic = read_published_rect_shape(&g, inner).expect("frame 2 inner shape");
        assert_eq!(ic.corners.map(|c| c.radius.px), [24.0; 4]);
        let badge_vis = read_visual_words(g.view(), badge).expect("badge visual");
        assert_eq!(Visual::OPACITY.get(badge_vis), 0.5);
    }
}
