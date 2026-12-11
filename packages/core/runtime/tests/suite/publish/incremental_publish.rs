//! Soundness and `CountingAlloc` zero-allocation tests for incremental `PublishOverrideBuffers`
//! (`cascade` / `shadow` / `TokenTable` / `ScenePublishOverrides`) and `ScrollContainerIndex`.

use std::sync::{Arc, Mutex};

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{
    ColorRgba, FrameId, NodeId, NvSceneView, NvScrollContainer, NvScrollOffset, SurfaceId,
    ValidatedEvents, NV_SCROLL_CONTAINER_ALLOW_Y, NV_SCROLL_CONTAINER_RTL,
};
use nativeview_engine::{
    NodePublishOverride, ScenePublishOverrides, Viewport, OVERRIDE_BACKGROUND, OVERRIDE_TEXT_COLOR,
    OVERRIDE_TRANSLATE_X,
};
use nativeview_store::{
    ChangeSet, Length, NodeStore, NvTable, Rgba, RowPatch, SemanticColorBindings,
    SemanticColorSlot, TableSlot, TokenPaletteId, Transaction, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    core_realization_order, Direction, Display, FlexDirection, Layout, Overflow, Responsive,
    ResponsiveRules, Scroll, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;
use nv_runtime::{
    AppFrame, FrameTickHook, RuntimeApp, RuntimeBuilder, SlotWaker, SurfaceRuntime, TickDemand,
};

const VP: Viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
type PendingTx = Arc<Mutex<Option<Box<dyn FnOnce(&mut Transaction<'_>) + Send>>>>;

fn palette(bg: ColorRgba, fg: ColorRgba, border: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut c = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    c[0] = bg;
    c[1] = fg;
    c[2] = border;
    c
}

fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view` borrows a live `SceneReadGuard` with `table_count` entries.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

fn read_words<T: NvTable>(view: &NvSceneView, id: NodeId) -> Option<Vec<u32>> {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() {
        return None;
    }
    // SAFETY: `idx < view.node_capacity` under the active read guard.
    let row = unsafe { &*view.rows.add(idx) };
    let s = T::slot().0 as usize;
    if (row.table_set[s >> 5] & (1u32 << (s & 31))) == 0 {
        return None;
    }
    let tv = find_table(view, T::slot())?;
    let w = tv.words as usize;
    if tv.owners.is_null() {
        if idx >= tv.row_count as usize || tv.rows.is_null() {
            return None;
        }
        // SAFETY: dense table exposes `row_count * w` contiguous `u32` words.
        let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
        return Some(rows[idx * w..(idx + 1) * w].to_vec());
    }
    let dir_slot = idx >> NV_ROW_INDEX_PAGE_BITS;
    if dir_slot >= tv.row_index_dir_len as usize || tv.row_index_dir.is_null() {
        return None;
    }
    // SAFETY: sparse directory has `row_index_dir_len` entries.
    let dir = unsafe { std::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
    let page = dir[dir_slot];
    if page == NV_ROW_INDEX_NO_PAGE || tv.row_index_pages.is_null() {
        return None;
    }
    let plen = NV_ROW_INDEX_PAGE_LEN as usize;
    // SAFETY: sparse pages slab has `row_index_page_count * plen` entries.
    let pages = unsafe {
        std::slice::from_raw_parts(tv.row_index_pages, tv.row_index_page_count as usize * plen)
    };
    let r = pages.get((page as usize) * plen + (idx & (plen - 1)))?.checked_sub(1)? as usize;
    if r >= tv.row_count as usize || tv.rows.is_null() {
        return None;
    }
    // SAFETY: `r < tv.row_count` under the active read guard.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(rows[r * w..(r + 1) * w].to_vec())
}

struct ScriptedApp {
    store: NodeStore,
    changes: ChangeSet,
    pending: PendingTx,
    initial_pending: bool,
}

impl ScriptedApp {
    fn new(store: NodeStore, changes: ChangeSet) -> (Self, PendingTx) {
        let pending: PendingTx = Arc::new(Mutex::new(None));
        (Self { store, changes, pending: Arc::clone(&pending), initial_pending: true }, pending)
    }
}

impl RuntimeApp for ScriptedApp {
    fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool { false }
    fn poll_async_work(&mut self) -> bool {
        self.initial_pending || self.pending.lock().unwrap().is_some()
    }
    fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
        if self.initial_pending {
            self.initial_pending = false;
            return AppFrame::Direct { changes: &self.changes };
        }
        if let Some(f) = self.pending.lock().unwrap().take() {
            let mut tx = self.store.tx();
            f(&mut tx);
            tx.commit_into(&mut self.changes);
            return AppFrame::Direct { changes: &self.changes };
        }
        AppFrame::Clean
    }
}

#[derive(Default)]
struct HookState {
    containers: Vec<NvScrollContainer>,
    overrides: Vec<NodePublishOverride>,
    dirty: bool,
    waker: Option<SlotWaker>,
}

impl HookState {
    fn set_overrides(&mut self, overrides: Vec<NodePublishOverride>) {
        self.overrides = overrides;
        self.dirty = true;
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

struct TestHook {
    state: Arc<Mutex<HookState>>,
    capture_containers: bool,
}

impl FrameTickHook for TestHook {
    fn demand(&self) -> TickDemand {
        if self.state.lock().unwrap().dirty { TickDemand::NextFrame } else { TickDemand::Idle }
    }
    fn bind_waker(&mut self, waker: SlotWaker) {
        self.state.lock().unwrap().waker = Some(waker);
    }
    fn has_publish_overrides(&self) -> bool {
        !self.state.lock().unwrap().overrides.is_empty()
    }
    fn take_publish_dirty(&mut self) -> bool {
        let mut st = self.state.lock().unwrap();
        let was = st.dirty;
        st.dirty = false;
        was
    }
    fn on_scroll(
        &mut self,
        _: &NodeStore,
        _: &[NvScrollOffset],
        containers: &[NvScrollContainer],
    ) -> TickDemand {
        if self.capture_containers {
            let mut st = self.state.lock().unwrap();
            st.containers.clear();
            st.containers.extend_from_slice(containers);
        }
        TickDemand::Idle
    }
    fn tick(&mut self, _: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand {
        TickDemand::Idle
    }
    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        for entry in &self.state.lock().unwrap().overrides {
            out.entries.push(*entry);
        }
    }
}

fn step(rt: &mut SurfaceRuntime, pending: &PendingTx, f: impl FnOnce(&mut Transaction<'_>) + Send + 'static) {
    *pending.lock().unwrap() = Some(Box::new(f));
    assert!(rt.tick(0.016).expect("tick"));
}

#[test]
fn ten_k_semantic_tokens_and_tick_hook_paint_edit_is_zero_alloc_and_exact() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (light_bg, light_fg, light_border) =
        (ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(241, 245, 249), ColorRgba::rgb(51, 65, 85));

    let cards = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(light_bg, light_fg, light_border));
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(320.0))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let mut cards = Vec::with_capacity(10_000);
        for i in 0..10_000usize {
            let c = tx.create();
            tx.edit::<Layout>(c).width(Length::points(300.0)).height(Length::points(24.0)).flex_shrink(0.0);
            tx.edit::<Visual>(c).background(Rgba::rgb((i & 255) as u8, 40, 80)).border_radius(4.0);
            // Half also bind `text_color` without an explicit `Typography` row (tests synthetic rows).
            tx.set_semantic_colors(
                c,
                SemanticColorBindings {
                    background: SemanticColorSlot::role(0),
                    border_color: SemanticColorSlot::role(2),
                    text_color: if i % 2 == 0 { SemanticColorSlot::role(1) } else { SemanticColorSlot::NONE },
                    ..SemanticColorBindings::EMPTY
                },
            );
            cards.push(c);
        }
        tx.set_children(scroll, &cards);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        cards
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("initial tick"));

    let (target, other) = (cards[0], cards[5_000]);
    for k in 1u8..=2 {
        step(&mut rt, &pending, move |tx| {
            tx.edit::<Visual>(target)
                .background(Rgba::rgb(k, 90, 180))
                .border_radius(6.0 + f32::from(k));
        });
    }

    *pending.lock().unwrap() = Some(Box::new(move |tx| {
        tx.edit::<Visual>(target).background(Rgba::rgb(42, 99, 200)).border_radius(12.0);
    }));
    let ((), allocs) = count_allocs(|| {
        assert!(rt.tick(0.016).expect("zero-alloc paint tick"));
    });
    assert_eq!(allocs, 0, "1-node paint mutation with 10k tokens + hook must allocate 0 bytes");

    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        let tv = read_words::<Visual>(v, target).expect("target visual");
        assert_eq!(Visual::BACKGROUND.get(&tv), Rgba::from(light_bg));
        assert_eq!(Visual::BORDER_COLOR.get(&tv), Rgba::from(light_border));
        assert_eq!(Visual::BORDER_RADIUS.get(&tv), 12.0);
        assert_eq!(Typography::COLOR.get(&read_words::<Typography>(v, target).unwrap()), Rgba::from(light_fg));
        let ov = read_words::<Visual>(v, other).expect("other visual");
        assert_eq!(Visual::BACKGROUND.get(&ov), Rgba::from(light_bg));
        assert_eq!(Visual::BORDER_RADIUS.get(&ov), 4.0);
        assert_eq!(Typography::COLOR.get(&read_words::<Typography>(v, other).unwrap()), Rgba::from(light_fg));
        assert!(read_words::<Typography>(v, cards[1]).is_none());
    }

    // Palette flip updates every bound node immediately.
    let (dark_bg, dark_fg, dark_border) =
        (ColorRgba::rgb(10, 15, 25), ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(90, 100, 120));
    step(&mut rt, &pending, move |tx| {
        tx.set_root_token_palette(palette(dark_bg, dark_fg, dark_border));
    });
    {
        let g = rt.acquire_scene().expect("acquire dark");
        let v = g.view();
        for &id in &[cards[0], cards[1], cards[5_000], cards[9_999]] {
            let vis = read_words::<Visual>(v, id).expect("dark vis");
            assert_eq!(Visual::BACKGROUND.get(&vis), Rgba::from(dark_bg));
            assert_eq!(Visual::BORDER_COLOR.get(&vis), Rgba::from(dark_border));
        }
        assert_eq!(Typography::COLOR.get(&read_words::<Typography>(v, cards[0]).unwrap()), Rgba::from(dark_fg));
        assert_eq!(Typography::COLOR.get(&read_words::<Typography>(v, cards[5_000]).unwrap()), Rgba::from(dark_fg));
    }
}

#[test]
fn scroll_containers_incremental_matches_exact_mutations_and_is_sorted() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (wrapper, sc_a, sc_b, sc_b_child, plain, media_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));

        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);

        let sc_a = tx.create();
        tx.edit::<Layout>(sc_a).width(Length::points(200.0)).height(Length::points(100.0)).flex_shrink(0.0);
        tx.edit::<Visual>(sc_a).overflow_y(Overflow::Scroll);

        let sc_b = tx.create();
        tx.edit::<Layout>(sc_b).width(Length::points(200.0)).height(Length::points(100.0)).flex_shrink(0.0);
        tx.edit::<Scroll>(sc_b);
        let sc_b_child = tx.create();
        tx.edit::<Layout>(sc_b_child).width(Length::points(200.0)).height(Length::points(240.0)).flex_shrink(0.0);
        tx.set_children(sc_b, &[sc_b_child]);

        let plain = tx.create();
        tx.edit::<Layout>(plain).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(plain).background(Rgba::rgb(10, 20, 30));

        let media_box = tx.create();
        tx.edit::<Layout>(media_box).width(Length::points(150.0)).height(Length::points(80.0));
        let mut p = RowPatch::new();
        p.set(Visual::OVERFLOW_Y, Overflow::Scroll);
        tx.edit::<Responsive>(media_box)
            .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
                query: MediaQuery::max_width(500),
                patch: p,
            }])));

        tx.set_children(wrapper, &[sc_a, sc_b, plain, media_box]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        tx.commit_into(&mut changes);
        (wrapper, sc_a, sc_b, sc_b_child, plain, media_box)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: true }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let snap = |st: &Arc<Mutex<HookState>>| st.lock().unwrap().containers.clone();
    let ids = |list: &[NvScrollContainer]| list.iter().map(|c| c.node_id).collect::<Vec<_>>();

    let c0 = snap(&hook_state);
    assert_eq!(ids(&c0), vec![sc_a, sc_b]);
    assert_eq!(c0[1].content_height, 240.0);
    assert_eq!(c0[0].flags & NV_SCROLL_CONTAINER_RTL, 0);

    // 1. Paint-only edit on `plain`: scroll containers stay identical.
    step(&mut rt, &pending, move |tx| { tx.edit::<Visual>(plain).background(Rgba::rgb(99, 88, 77)); });
    assert_eq!(snap(&hook_state), c0);

    // 2. Toggle `overflow_y: Scroll` ON for `plain`, resize `sc_b_child`, set `border_width` on `sc_a`.
    step(&mut rt, &pending, move |tx| {
        tx.edit::<Visual>(plain).overflow_y(Overflow::Scroll);
        tx.edit::<Layout>(sc_b_child).height(Length::points(420.0));
        tx.edit::<Visual>(sc_a).border_width(3.0);
    });
    let c1 = snap(&hook_state);
    assert_eq!(ids(&c1), vec![sc_a, sc_b, plain]);
    assert_eq!(c1[0].border_width, 3.0);
    assert_eq!(c1[1].content_height, 420.0);
    assert_ne!(c1[2].flags & NV_SCROLL_CONTAINER_ALLOW_Y, 0);

    // 3. `Direction::Rtl` on `wrapper` -> descendant scroll containers pick up RTL flag.
    step(&mut rt, &pending, move |tx| { tx.edit::<Layout>(wrapper).direction(Direction::Rtl); });
    assert!(snap(&hook_state).iter().all(|c| (c.flags & NV_SCROLL_CONTAINER_RTL) != 0));

    // 4. Hide `sc_a` with `Display::None` -> `sc_a` leaves scroll containers immediately.
    step(&mut rt, &pending, move |tx| { tx.edit::<Layout>(sc_a).display(Display::None); });
    assert_eq!(ids(&snap(&hook_state)), vec![sc_b, plain]);

    // 5. Unhide `sc_a` and turn `plain` overflow OFF -> `sc_a`, `sc_b` return in sorted order.
    step(&mut rt, &pending, move |tx| {
        tx.edit::<Layout>(sc_a).display(Display::Flex);
        tx.edit::<Visual>(plain).overflow_y(Overflow::Visible);
    });
    assert_eq!(ids(&snap(&hook_state)), vec![sc_a, sc_b]);

    // 6. Narrow viewport triggers `@media (max-width: 500)` on `media_box`.
    rt.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 }).expect("narrow");
    assert!(rt.tick(0.032).expect("narrow tick"));
    assert_eq!(ids(&snap(&hook_state)), vec![sc_a, sc_b, media_box]);

    // 7. Remove `sc_a`.
    step(&mut rt, &pending, move |tx| { tx.remove(sc_a); });
    assert_eq!(ids(&snap(&hook_state)), vec![sc_b, media_box]);
}

#[test]
fn token_detach_reattach_slot_recycle_and_motion_overrides_restore_exact_values() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (tok_bg, tok_fg, tok_border) =
        (ColorRgba::rgb(20, 30, 40), ColorRgba::rgb(200, 210, 220), ColorRgba::rgb(60, 70, 80));
    let (base_bg, anim_bg, anim_fg) =
        (Rgba::rgb(11, 22, 33), ColorRgba::rgb(250, 50, 50), ColorRgba::rgb(10, 250, 10));

    let (token_node, recycle_target, plain_node) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(tok_bg, tok_fg, tok_border));
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));

        let token_node = tx.create();
        tx.edit::<Layout>(token_node).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(token_node).background(base_bg).border_radius(5.0);
        tx.edit::<Typography>(token_node).font_size(14.0);
        tx.set_semantic_colors(token_node, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            text_color: SemanticColorSlot::role(1),
            ..SemanticColorBindings::EMPTY
        });

        let recycle_target = tx.create();
        tx.edit::<Layout>(recycle_target).width(Length::points(100.0)).height(Length::points(40.0));
        tx.set_semantic_colors(recycle_target, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            text_color: SemanticColorSlot::role(1),
            ..SemanticColorBindings::EMPTY
        });

        let plain_node = tx.create();
        tx.edit::<Layout>(plain_node).width(Length::points(100.0)).height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[token_node, recycle_target, plain_node]);
        tx.commit_into(&mut changes);
        (token_node, recycle_target, plain_node)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    // 1. Detach `Visual` while semantic binding stays -> synthetic Visual with defaults + `tok_bg`.
    step(&mut rt, &pending, move |tx| { tx.detach::<Visual>(token_node); });
    {
        let g = rt.acquire_scene().expect("detached");
        let vis = read_words::<Visual>(g.view(), token_node).expect("synthetic visual");
        assert_eq!(Visual::BACKGROUND.get(&vis), Rgba::from(tok_bg));
        assert_eq!(Visual::BORDER_RADIUS.get(&vis), 0.0);
    }

    // 2. Re-attach `Visual` with custom `border_radius(9.0)`.
    step(&mut rt, &pending, move |tx| {
        tx.edit::<Visual>(token_node).background(base_bg).border_radius(9.0);
    });
    {
        let g = rt.acquire_scene().expect("reattached");
        let vis = read_words::<Visual>(g.view(), token_node).expect("reattached visual");
        assert_eq!(Visual::BACKGROUND.get(&vis), Rgba::from(tok_bg));
        assert_eq!(Visual::BORDER_RADIUS.get(&vis), 9.0);
    }

    // 3. Remove `recycle_target` and recycle its exact `NodeIndex` slot for a plain node.
    let old_idx = recycle_target.index();
    let new_slot_id = Arc::new(Mutex::new(NodeId::NULL));
    let new_slot_out = Arc::clone(&new_slot_id);
    step(&mut rt, &pending, move |tx| { tx.remove(recycle_target); });
    step(&mut rt, &pending, move |tx| {
        let fresh = tx.create();
        tx.edit::<Layout>(fresh).width(Length::points(80.0)).height(Length::points(30.0));
        tx.edit::<Visual>(fresh).background(Rgba::rgb(7, 8, 9));
        tx.set_children(NodeId::ROOT, &[token_node, fresh, plain_node]);
        *new_slot_out.lock().unwrap() = fresh;
    });
    let recycled = *new_slot_id.lock().unwrap();
    assert_eq!(recycled.index(), old_idx);
    assert_ne!(recycled, recycle_target);
    {
        let g = rt.acquire_scene().expect("recycled");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(v, recycled).unwrap()), Rgba::rgb(7, 8, 9));
        assert!(read_words::<Typography>(v, recycled).is_none());
    }

    // 4. Layer animated `ScenePublishOverrides` on top of `token_node` + synthetic `plain_node`.
    hook_state.lock().unwrap().set_overrides(vec![
        NodePublishOverride {
            node: token_node,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TEXT_COLOR | OVERRIDE_TRANSLATE_X,
            background: anim_bg,
            text_color: anim_fg,
            transform: Transform2D::translate(15.0, 0.0),
            ..NodePublishOverride::default()
        },
        NodePublishOverride {
            node: plain_node,
            mask: OVERRIDE_BACKGROUND,
            background: anim_bg,
            ..NodePublishOverride::default()
        },
    ]);
    assert!(rt.tick(0.016).expect("motion active"));
    {
        let g = rt.acquire_scene().expect("animated");
        let v = g.view();
        let vis = read_words::<Visual>(v, token_node).unwrap();
        assert_eq!(Visual::BACKGROUND.get(&vis), Rgba::from(anim_bg));
        assert_eq!(Visual::BORDER_RADIUS.get(&vis), 9.0);
        let typo = read_words::<Typography>(v, token_node).unwrap();
        assert_eq!(Typography::COLOR.get(&typo), Rgba::from(anim_fg));
        assert_eq!(Typography::FONT_SIZE.get(&typo), 14.0);
        assert_eq!(Transform::TRANSLATE_X.get(&read_words::<Transform>(v, token_node).unwrap()), 15.0);
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(v, plain_node).unwrap()), Rgba::from(anim_bg));
    }

    // 5. Clear animated overrides -> `token_node` restores token colors; `plain_node` detaches.
    hook_state.lock().unwrap().set_overrides(Vec::new());
    assert!(rt.tick(0.032).expect("motion settle"));
    {
        let g = rt.acquire_scene().expect("settled");
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(v, token_node).unwrap()), Rgba::from(tok_bg));
        assert_eq!(Typography::COLOR.get(&read_words::<Typography>(v, token_node).unwrap()), Rgba::from(tok_fg));
        assert!(read_words::<Transform>(v, token_node).is_none());
        assert!(read_words::<Visual>(v, plain_node).is_none());
    }

    // 6. Clear semantic colors -> restores concrete `base_bg`.
    step(&mut rt, &pending, move |tx| { tx.clear_semantic_colors(token_node); });
    {
        let g = rt.acquire_scene().expect("cleared");
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(g.view(), token_node).unwrap()), base_bg);
    }
}

#[test]
fn scoped_palette_binding_and_reparenting_update_descendant_tokens() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (root_bg, scoped_bg, fg, border) = (
        ColorRgba::rgb(240, 240, 240),
        ColorRgba::rgb(120, 40, 220),
        ColorRgba::rgb(10, 10, 10),
        ColorRgba::rgb(80, 80, 80),
    );

    let (scope_a, scope_b, child, scoped_pid) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(root_bg, fg, border));
        let scoped_pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("purple"),
            palette(scoped_bg, fg, border),
        );
        let (scope_a, scope_b, child) = (tx.create(), tx.create(), tx.create());
        for &n in &[scope_a, scope_b, child] {
            tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
        }
        tx.bind_node_token_palette(scope_b, scoped_pid);
        tx.set_semantic_colors(child, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            ..SemanticColorBindings::EMPTY
        });
        tx.set_children(scope_a, &[child]);
        tx.set_children(NodeId::ROOT, &[scope_a, scope_b]);
        tx.commit_into(&mut changes);
        (scope_a, scope_b, child, scoped_pid)
    };

    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::ROOT).viewport(VP).app(Box::new(app)).build();
    assert!(rt.tick(0.0).expect("init"));
    let child_bg = |rt: &SurfaceRuntime| {
        Visual::BACKGROUND.get(&read_words::<Visual>(rt.acquire_scene().unwrap().view(), child).unwrap())
    };

    assert_eq!(child_bg(&rt), Rgba::from(root_bg));
    step(&mut rt, &pending, move |tx| {
        tx.set_children(scope_a, &[]);
        tx.set_children(scope_b, &[child]);
    });
    assert_eq!(child_bg(&rt), Rgba::from(scoped_bg));
    step(&mut rt, &pending, move |tx| { tx.unbind_node_token_palette(scope_b); });
    assert_eq!(child_bg(&rt), Rgba::from(root_bg));
    step(&mut rt, &pending, move |tx| { tx.bind_node_token_palette(scope_b, scoped_pid); });
    assert_eq!(child_bg(&rt), Rgba::from(scoped_bg));
}
