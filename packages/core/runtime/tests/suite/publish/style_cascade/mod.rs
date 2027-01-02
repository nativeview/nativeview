//! Integration tests for Wave 3.14: folding `StyleCascade` (`@media` / `@container` /
//! `StateRules`) into `PublishOverrideBuffers` with exact `base -> @media -> @container ->
//! StateRules -> motion` precedence, synthetic rows, inherited typography, and zero churn.

mod zero_alloc;

use std::sync::{Arc, Mutex};

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, NvSceneView,
    SurfaceId, TimestampUs, ValidatedEvents, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::ext::frame::{
    FrameTickHook, NodePublishOverride, ScenePublishOverrides, TickDemand, OVERRIDE_BACKGROUND,
    OVERRIDE_TRANSFORM,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{
    ChangeSet, Length, NodeStore, NvTable, Rgba, RowPatch, TableSlot, Transaction,
};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::{MediaEnv, MediaQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    BackgroundFillRes, ContainerType, Interaction, Layout, Responsive,
    TextContent, Transform, Typography, Visibility, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::{BackgroundFill, GradientStop, StylePatchExt};
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

const RED: Rgba = Rgba::rgb(220, 38, 38);
const GREEN: Rgba = Rgba::rgb(22, 163, 74);
const BLUE: Rgba = Rgba::rgb(37, 99, 235);
const YELLOW: Rgba = Rgba::rgb(234, 179, 8);
const PURPLE: Rgba = Rgba::rgb(147, 51, 234);
const WHITE: Rgba = Rgba::rgb(255, 255, 255);

fn vp(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view` is borrowed from a live `SceneReadGuard` with `table_count` contiguous views.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

fn node_has_table_bit(view: &NvSceneView, id: NodeId, slot: TableSlot) -> bool {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() { return false; }
    // SAFETY: `idx < view.node_capacity` and `view.rows` is valid for `node_capacity` rows.
    let row = unsafe { &*view.rows.add(idx) };
    let s = slot.0 as usize;
    (row.table_set[s >> 5] & (1u32 << (s & 31))) != 0
}

pub(super) fn read_table_words<T: NvTable>(view: &NvSceneView, id: NodeId) -> Option<&[u32]> {
    if !node_has_table_bit(view, id, T::slot()) { return None; }
    let tv = find_table(view, T::slot())?;
    let (w, idx) = (tv.words as usize, id.index());
    if tv.owners.is_null() {
        if idx >= tv.row_count as usize || tv.rows.is_null() { return None; }
        // SAFETY: dense table exposes `row_count * words` contiguous `u32` words for the guard's lifetime.
        let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
        return Some(&rows[idx * w..(idx + 1) * w]);
    }
    let dir_slot = idx >> NV_ROW_INDEX_PAGE_BITS;
    if dir_slot >= tv.row_index_dir_len as usize || tv.row_index_dir.is_null() { return None; }
    // SAFETY: sparse row-index directory has `row_index_dir_len` entries under the active read guard.
    let dir = unsafe { std::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
    let page = dir[dir_slot];
    if page == NV_ROW_INDEX_NO_PAGE || tv.row_index_pages.is_null() { return None; }
    let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
    // SAFETY: sparse row-index pages slab has `row_index_page_count * page_len` entries.
    let pages = unsafe { std::slice::from_raw_parts(tv.row_index_pages, tv.row_index_page_count as usize * page_len) };
    let r = pages.get((page as usize) * page_len + (idx & (page_len - 1)))?.checked_sub(1)? as usize;
    if r >= tv.row_count as usize || tv.rows.is_null() { return None; }
    // SAFETY: `r < tv.row_count` and `tv.rows` holds `row_count * words` contiguous `u32` words.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(&rows[r * w..(r + 1) * w])
}

fn read_dirty_indices(view: &NvSceneView) -> Vec<u32> {
    if view.dirty_count == 0 || view.dirty_indices.is_null() { return Vec::new(); }
    // SAFETY: `view.dirty_indices` holds `view.dirty_count` valid node indices for the read guard.
    unsafe { std::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) }.to_vec()
}

fn read_table_dirty_detached(view: &NvSceneView, slot: TableSlot) -> (Vec<NodeId>, Vec<NodeId>) {
    let Some(tv) = find_table(view, slot) else { return (Vec::new(), Vec::new()); };
    let dirty = if tv.dirty_count == 0 || tv.dirty_owners.is_null() { Vec::new() } else {
        // SAFETY: `tv.dirty_owners` holds `tv.dirty_count` valid `NodeId`s under the read guard.
        unsafe { std::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) }.to_vec()
    };
    let detached = if tv.detached_count == 0 || tv.detached_owners.is_null() { Vec::new() } else {
        // SAFETY: `tv.detached_owners` holds `tv.detached_count` valid `NodeId`s under the read guard.
        unsafe { std::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }.to_vec()
    };
    (dirty, detached)
}

struct WireSession {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl WireSession {
    fn new(width: f32) -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(vp(width)).build(),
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
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }

    fn resize(&mut self, width: f32) -> bool {
        self.rt.set_viewport(vp(width)).expect("resize");
        self.rt.tick(0.0).expect("tick")
    }
}

#[test]
fn media_visual_transform_typography_override_toggle_and_zero_churn() {
    let mut s = WireSession::new(800.0);
    let (card, label, sibling) = s.commit(|tx| {
        let (card, label, sibling) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(card).width(Length::points(120.0)).height(Length::points(60.0));
        tx.edit::<Visual>(card)
            .background(BLUE)
            .border_width(1.0)
            .border_color(WHITE)
            .opacity(1.0);
        tx.edit::<Transform>(card).translate_x(0.0).scale_x(1.0);
        tx.edit::<Typography>(card).color(WHITE).font_size(14.0);
        tx.edit::<TextContent>(label).text("Hello");
        tx.edit::<Layout>(sibling).width(Length::points(40.0)).height(Length::points(20.0));
        tx.edit::<Visual>(sibling).background(GREEN);

        let mut narrow_patch = RowPatch::new()
            .bg(ColorRgba::from(RED))
            .border_color(ColorRgba::from(YELLOW))
            .border_width(3.0)
            .border_radius(8.0)
            .opacity(0.6)
            .outline_color(ColorRgba::from(PURPLE))
            .outline_width(2.0)
            .outline_offset(4.0)
            .z_index(7)
            .color(ColorRgba::from(YELLOW))
            .font_size(20.0)
            .font_weight(700);
        narrow_patch.set(Visual::VISIBILITY, Visibility::Hidden);
        narrow_patch.set(Transform::TRANSLATE_X, 12.0);
        narrow_patch.set(Transform::SCALE_X, 1.25);

        let dark_patch = RowPatch::new().bg(ColorRgba::from(PURPLE));
        tx.edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::max_width(600)), narrow_patch),
            StyleRule::new(RulePredicate::media(MediaQuery::dark()), dark_patch),
        ])));
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card, sibling]);
        (card, label, sibling)
    });

    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, card).expect("card visual")), BLUE);
        assert_eq!(Transform::TRANSLATE_X.get(read_table_words::<Transform>(v, card).expect("card tf")), 0.0);
        assert_eq!(Typography::COLOR.get(read_table_words::<Typography>(v, card).expect("card typo")), WHITE);
    }

    assert!(s.resize(500.0));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, card).expect("shadow visual");
        assert_eq!(Visual::BACKGROUND.get(vis), RED);
        assert_eq!(Visual::BORDER_COLOR.get(vis), YELLOW);
        assert_eq!(Visual::BORDER_WIDTH.get(vis), 3.0);
        assert_eq!(Visual::BORDER_RADIUS.get(vis), 8.0);
        assert_eq!(Visual::OPACITY.get(vis), 0.6);
        assert_eq!(Visual::OUTLINE_COLOR.get(vis), PURPLE);
        assert_eq!(Visual::OUTLINE_WIDTH.get(vis), 2.0);
        assert_eq!(Visual::OUTLINE_OFFSET.get(vis), 4.0);
        assert_eq!(Visual::VISIBILITY.get(vis), Visibility::Hidden);
        assert_eq!(Visual::Z_INDEX.get(vis), Some(7));

        let tf = read_table_words::<Transform>(v, card).expect("shadow tf");
        assert_eq!(Transform::TRANSLATE_X.get(tf), 12.0);
        assert_eq!(Transform::SCALE_X.get(tf), 1.25);

        let ty = read_table_words::<Typography>(v, card).expect("shadow typo");
        assert_eq!(Typography::COLOR.get(ty), YELLOW);
        assert_eq!(Typography::FONT_SIZE.get(ty), 20.0);
        assert_eq!(Typography::FONT_WEIGHT.get(ty), 700);

        let dirty = read_dirty_indices(v);
        assert!(dirty.contains(&(card.index() as u32)));
        assert!(dirty.contains(&(label.index() as u32)), "inheriting text child must be dirty");
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&card));
        assert!(read_table_dirty_detached(v, Transform::slot()).0.contains(&card));
        assert!(read_table_dirty_detached(v, Typography::slot()).0.contains(&card));
    }

    // Unrelated commit on sibling: shadow values stay patched with ZERO churn.
    s.commit(|tx| { tx.edit::<Visual>(sibling).background(BLUE); });
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, card).expect("steady visual")), RED);
        let dirty = read_dirty_indices(v);
        assert!(!dirty.contains(&(card.index() as u32)), "zero churn on card: {dirty:?}");
        assert!(!dirty.contains(&(label.index() as u32)), "zero churn on label: {dirty:?}");
        assert!(!read_table_dirty_detached(v, Visual::slot()).0.contains(&card));
        assert!(!read_table_dirty_detached(v, Transform::slot()).0.contains(&card));
        assert!(!read_table_dirty_detached(v, Typography::slot()).0.contains(&card));
    }

    // Toggle dark mode via `set_media_env`: dark rule layers on top of narrow rule.
    assert!(s.rt.set_media_env(MediaEnv { dark_mode: true, ..MediaEnv::default() }).expect("dark"));
    assert!(s.rt.tick(0.0).expect("tick dark"));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, card).expect("dark visual");
        assert_eq!(Visual::BACKGROUND.get(vis), PURPLE);
        assert_eq!(Visual::BORDER_WIDTH.get(vis), 3.0);
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&card));
        assert!(!read_table_dirty_detached(v, Transform::slot()).0.contains(&card));
    }

    // Restore light + wide: settles cleanly back to base store.
    assert!(s.rt.set_media_env(MediaEnv::default()).expect("light"));
    assert!(s.resize(800.0));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, card).expect("card visual")), BLUE);
        assert_eq!(Transform::TRANSLATE_X.get(read_table_words::<Transform>(v, card).expect("card tf")), 0.0);
        assert_eq!(Typography::COLOR.get(read_table_words::<Typography>(v, card).expect("card typo")), WHITE);
        assert!(read_dirty_indices(v).contains(&(label.index() as u32)));
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&card));
        assert!(read_table_dirty_detached(v, Transform::slot()).0.contains(&card));
        assert!(read_table_dirty_detached(v, Typography::slot()).0.contains(&card));
    }
}

#[test]
fn solid_cascade_background_clears_base_gradient_fill_resource() {
    let mut s = WireSession::new(800.0);
    let box_id = s.commit(|tx| {
        let id = tx.create();
        let grad = BackgroundFillRes(BackgroundFill::linear(
            90.0,
            vec![
                GradientStop { offset: 0.0, color: ColorRgba::from(RED) },
                GradientStop { offset: 1.0, color: ColorRgba::from(BLUE) },
            ],
        ));
        tx.edit::<Layout>(id).width(Length::points(100.0)).height(Length::points(50.0));
        tx.set_resource(id, Visual::BACKGROUND_FILL, Some(&grad));
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(500)),
            RowPatch::new().bg(ColorRgba::from(GREEN)),
        )])));
        tx.set_children(NodeId::ROOT, &[id]);
        id
    });

    {
        let g = s.rt.acquire_scene().expect("acquire");
        let vis = read_table_words::<Visual>(g.view(), box_id).expect("base visual");
        assert_ne!(vis[Visual::BACKGROUND_FILL.word() as usize], 0);
    }
    assert!(s.resize(400.0));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let vis = read_table_words::<Visual>(g.view(), box_id).expect("narrow visual");
        assert_eq!(Visual::BACKGROUND.get(vis), GREEN);
        assert_eq!(vis[Visual::BACKGROUND_FILL.word() as usize], 0);
    }
}

#[test]
fn container_query_visual_and_typography_override_and_resize_toggle() {
    let mut s = WireSession::new(800.0);
    let (container, child, sibling) = s.commit(|tx| {
        let (container, child, sibling) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(container)
            .width(Length::points(400.0))
            .height(Length::points(120.0))
            .container_type(ContainerType::InlineSize);
        tx.edit::<Layout>(child).width(Length::points(100.0)).height(Length::points(50.0));
        tx.edit::<Visual>(child).background(BLUE).border_width(0.0).opacity(1.0);
        tx.edit::<Typography>(child).color(WHITE).font_size(16.0);
        tx.edit::<Responsive>(child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(250)),
                RowPatch::new()
                    .bg(ColorRgba::from(RED))
                    .border_width(4.0)
                    .border_color(ColorRgba::from(GREEN))
                    .opacity(0.75)
                    .color(ColorRgba::from(YELLOW))
                    .font_size(12.0),
            ),
        ])));
        tx.edit::<Layout>(sibling).width(Length::points(20.0)).height(Length::points(20.0));
        tx.set_children(container, &[child]);
        tx.set_children(NodeId::ROOT, &[container, sibling]);
        (container, child, sibling)
    });

    {
        let g = s.rt.acquire_scene().expect("acquire");
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(g.view(), child).expect("wide visual")), BLUE);
    }

    s.commit(|tx| { tx.edit::<Layout>(container).width(Length::points(200.0)); });
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, child).expect("narrow visual");
        assert_eq!(Visual::BACKGROUND.get(vis), RED);
        assert_eq!(Visual::BORDER_WIDTH.get(vis), 4.0);
        assert_eq!(Visual::BORDER_COLOR.get(vis), GREEN);
        assert_eq!(Visual::OPACITY.get(vis), 0.75);
        let ty = read_table_words::<Typography>(v, child).expect("narrow typo");
        assert_eq!(Typography::COLOR.get(ty), YELLOW);
        assert_eq!(Typography::FONT_SIZE.get(ty), 12.0);
        assert!(read_dirty_indices(v).contains(&(child.index() as u32)));
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&child));
    }

    s.commit(|tx| { tx.edit::<Visual>(sibling).background(PURPLE); });
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, child).expect("steady container visual")), RED);
        assert!(!read_dirty_indices(v).contains(&(child.index() as u32)));
        assert!(!read_table_dirty_detached(v, Visual::slot()).0.contains(&child));
    }

    s.commit(|tx| { tx.edit::<Layout>(container).width(Length::points(400.0)); });
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, child).expect("restored container visual");
        assert_eq!(Visual::BACKGROUND.get(vis), BLUE);
        assert_eq!(Visual::BORDER_WIDTH.get(vis), 0.0);
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&child));
    }
}

struct DirectTestApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
}

impl DirectTestApp {
    fn new(build: impl FnOnce(&mut Transaction<'_>)) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            build(&mut tx);
            tx.commit_into(&mut changes);
        }
        Self { store, changes, dirty: true }
    }
}

impl RuntimeApp for DirectTestApp {
    fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if self.dirty {
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        } else {
            AppFrame::Clean
        }
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
}

#[derive(Default)]
struct MotionState {
    active: Option<NodePublishOverride>,
    settled_visual: Vec<NodeId>,
    settled_transform: Vec<NodeId>,
    publish_dirty: bool,
}

struct TestMotionHook {
    state: Arc<Mutex<MotionState>>,
}

impl FrameTickHook for TestMotionHook {
    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }
    fn take_publish_dirty(&mut self) -> bool {
        std::mem::take(&mut self.state.lock().expect("motion lock").publish_dirty)
    }
    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        let s = self.state.lock().expect("motion lock");
        if let Some(entry) = s.active {
            out.entries.push(entry);
        }
        out.settled_visual.extend_from_slice(&s.settled_visual);
        out.settled_transform.extend_from_slice(&s.settled_transform);
    }
    fn has_publish_overrides(&self) -> bool {
        let s = self.state.lock().expect("motion lock");
        s.active.is_some() || !s.settled_visual.is_empty() || !s.settled_transform.is_empty()
    }
}

#[test]
fn state_rules_hover_active_focus_precedence_with_motion_and_settle_to_state() {
    let mut btn_slot = NodeId::NULL;
    let app = DirectTestApp::new(|tx| {
        let btn = tx.create();
        btn_slot = btn;
        tx.edit::<Layout>(btn).width(Length::points(120.0)).height(Length::points(50.0));
        tx.edit::<Visual>(btn).background(BLUE).outline_width(0.0);
        tx.edit::<Interaction>(btn).focusable(true).listen(InteractionEvent::Press);
        let mut hover_patch = RowPatch::new().bg(ColorRgba::from(RED)).color(ColorRgba::from(YELLOW));
        hover_patch.set(Transform::SCALE_X, 1.1);
        let active_patch = RowPatch::new().bg(ColorRgba::from(GREEN));
        let focus_patch = RowPatch::new().outline_width(2.0).outline_color(ColorRgba::from(BLUE));
        tx.set_resource(
            btn,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::state(InteractionState::HOVER), hover_patch),
                StyleRule::new(RulePredicate::state(InteractionState::ACTIVE), active_patch),
                StyleRule::new(RulePredicate::state(InteractionState::FOCUS), focus_patch),
            ])),
        );
        tx.set_children(NodeId::ROOT, &[btn]);
    });
    let btn = btn_slot;

    let mut rt = RuntimeBuilder::new().viewport(vp(400.0)).app(Box::new(app)).build();
    let motion = Arc::new(Mutex::new(MotionState::default()));
    let (_hook_id, waker) = rt
        .add_tick_hook(Box::new(TestMotionHook { state: Arc::clone(&motion) }))
        .expect("add hook");
    assert!(rt.tick(0.0).expect("initial tick"));

    // 1. Hover via raw mouse move -> visual-only state change triggers `scene_dirty` + publish.
    let mut evs = EventBatchBuf::new();
    let push_mouse = |buf: &mut EventBatchBuf, ts: u64, kind: InteractionEvent, x: f32, y: f32, btn: u16| {
        buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(ts), event: kind, x, y, pointer_id: 1, buttons: btn, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    };
    push_mouse(&mut evs, 10, InteractionEvent::PointerMove, 40.0, 20.0, 0);
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).expect("hover").scene_dirty);
    assert!(rt.tick(0.0).expect("publish hover"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, btn).expect("hover visual")), RED);
        assert_eq!(Transform::SCALE_X.get(read_table_words::<Transform>(v, btn).expect("hover tf")), 1.1);
        assert_eq!(Typography::COLOR.get(read_table_words::<Typography>(v, btn).expect("hover typo")), YELLOW);
    }

    // 2. Press (:active) beats :hover; release + :focus adds outline.
    evs.clear();
    push_mouse(&mut evs, 11, InteractionEvent::PointerDown, 40.0, 20.0, 1);
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).expect("press").scene_dirty);
    assert!(rt.tick(0.0).expect("publish active"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, btn).expect("active visual")), GREEN);
        assert_eq!(Transform::SCALE_X.get(read_table_words::<Transform>(v, btn).expect("active tf")), 1.1);
    }

    evs.clear();
    push_mouse(&mut evs, 12, InteractionEvent::PointerUp, 40.0, 20.0, 0);
    let _ = rt.dispatch_events_with_outcome(evs.as_validated()).expect("up");
    evs.clear();
    evs.push_focus(SurfaceId::ROOT, btn, TimestampUs(20));
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).expect("focus").scene_dirty);
    assert!(rt.tick(0.0).expect("publish focus"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let vis = read_table_words::<Visual>(g.view(), btn).expect("focus visual");
        assert_eq!(Visual::BACKGROUND.get(vis), RED);
        assert_eq!(Visual::OUTLINE_WIDTH.get(vis), 2.0);
        assert_eq!(Visual::OUTLINE_COLOR.get(vis), BLUE);
    }

    // 3. Running motion override beats static :hover / :focus.
    {
        let mut m = motion.lock().expect("motion lock");
        m.active = Some(NodePublishOverride {
            node: btn,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSFORM,
            background: ColorRgba::from(PURPLE),
            transform: Transform2D { scale_x: 1.5, scale_y: 1.0, origin_x: 0.5, origin_y: 0.5, ..Default::default() },
            ..Default::default()
        });
        m.publish_dirty = true;
    }
    waker.wake();
    assert!(rt.tick(0.016).expect("publish motion"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, btn).expect("motion visual");
        assert_eq!(Visual::BACKGROUND.get(vis), PURPLE);
        assert_eq!(Visual::OUTLINE_WIDTH.get(vis), 2.0);
        assert_eq!(Transform::SCALE_X.get(read_table_words::<Transform>(v, btn).expect("motion tf")), 1.5);
    }

    // 4. Motion settles while :hover + :focus remain active -> settles back to :hover + :focus.
    {
        let mut m = motion.lock().expect("motion lock");
        m.active = None;
        m.settled_visual.push(btn);
        m.settled_transform.push(btn);
        m.publish_dirty = true;
    }
    waker.wake();
    assert!(rt.tick(0.016).expect("settle motion"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, btn).expect("settled visual");
        assert_eq!(Visual::BACKGROUND.get(vis), RED);
        assert_eq!(Visual::OUTLINE_WIDTH.get(vis), 2.0);
        assert_eq!(Transform::SCALE_X.get(read_table_words::<Transform>(v, btn).expect("settled tf")), 1.1);
        assert!(read_table_dirty_detached(v, Transform::slot()).1.is_empty());
    }

    // 5. Leave + blur -> settles cleanly back to base store (`Transform` + `Typography` detached).
    {
        let mut m = motion.lock().expect("motion lock");
        m.settled_visual.clear();
        m.settled_transform.clear();
    }
    evs.clear();
    push_mouse(&mut evs, 30, InteractionEvent::PointerLeave, -10.0, -10.0, 0);
    evs.push_blur(SurfaceId::ROOT, btn, TimestampUs(31));
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).expect("leave+blur").scene_dirty);
    assert!(rt.tick(0.016).expect("publish base"));
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, btn).expect("base visual")), BLUE);
        assert_eq!(Visual::OUTLINE_WIDTH.get(read_table_words::<Visual>(v, btn).expect("base outline")), 0.0);
        assert!(read_table_words::<Transform>(v, btn).is_none());
        assert!(read_table_words::<Typography>(v, btn).is_none());
        assert!(read_table_dirty_detached(v, Transform::slot()).1.contains(&btn));
        assert!(read_table_dirty_detached(v, Typography::slot()).1.contains(&btn));
    }
}

#[test]
fn synthetic_rows_created_and_detached_cleanly_when_no_base_tables_exist() {
    let mut s = WireSession::new(800.0);
    let node = s.commit(|tx| {
        let id = tx.create();
        tx.edit::<Layout>(id).width(Length::points(80.0)).height(Length::points(40.0));
        let mut patch = RowPatch::new().bg(ColorRgba::from(RED)).color(ColorRgba::from(GREEN));
        patch.set(Transform::ROTATE_DEG, 15.0);
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(500)),
            patch,
        )])));
        tx.set_children(NodeId::ROOT, &[id]);
        id
    });

    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert!(!node_has_table_bit(v, node, Visual::slot()));
        assert!(!node_has_table_bit(v, node, Transform::slot()));
        assert!(!node_has_table_bit(v, node, Typography::slot()));
    }

    assert!(s.resize(400.0));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(read_table_words::<Visual>(v, node).expect("synth visual")), RED);
        assert_eq!(Transform::ROTATE_DEG.get(read_table_words::<Transform>(v, node).expect("synth tf")), 15.0);
        assert_eq!(Typography::COLOR.get(read_table_words::<Typography>(v, node).expect("synth typo")), GREEN);
        assert!(read_table_dirty_detached(v, Visual::slot()).0.contains(&node));
        assert!(read_table_dirty_detached(v, Transform::slot()).0.contains(&node));
        assert!(read_table_dirty_detached(v, Typography::slot()).0.contains(&node));
    }

    assert!(s.resize(800.0));
    {
        let g = s.rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert!(!node_has_table_bit(v, node, Visual::slot()));
        assert!(!node_has_table_bit(v, node, Transform::slot()));
        assert!(!node_has_table_bit(v, node, Typography::slot()));
        assert!(read_table_dirty_detached(v, Visual::slot()).1.contains(&node));
        assert!(read_table_dirty_detached(v, Transform::slot()).1.contains(&node));
        assert!(read_table_dirty_detached(v, Typography::slot()).1.contains(&node));
    }
}
