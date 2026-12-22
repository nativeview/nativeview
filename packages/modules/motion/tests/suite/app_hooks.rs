//! [`install_tick_hooks`] from an app's `NvApp::install_tick_hooks`, the path every native host
//! takes: the runtime registers both motion hooks over the C ABI when it attaches the app, they
//! play transitions, presence exits, layout projection, and motion values, a motion value
//! animated from app code wakes an idle runtime without any commit, active frames allocate
//! nothing, and both hooks go away with the app.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nativeview_abi::{FrameId, Key64, NodeId, NvSceneView, SurfaceId, ValidatedEvents};
use nativeview_engine::{NvApp, TickHookRegistrar, Viewport};
use nativeview_motion::value::{with_timing, MotionChannel};
use nativeview_motion::{
    install_tick_hooks, is_exit_pending, on_exit_settled, write_layout_projection, write_presence_motion,
    DeclarativeMotionHandle, EasingCurve, ExitToken, LayoutAnimMode, LayoutProjection, Motion, MotionPose,
    MotionValues, PresenceMotion, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, Prop, Transaction};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::app::NvAppAdapter;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, TickDemand};

use crate::common::{read_prop, scene_rect};

fn register() {
    nativeview_tables::tables::register_core_tables();
    let _ = Motion::slot();
}

const DT: f32 = 1.0 / 120.0;

/// The app's authored store; `render` sends its pending changes as `NV02`.
#[derive(Default)]
struct Scene {
    store: NodeStore,
    changes: ChangeSet,
    renders: u32,
}

/// What the app shares with the test.
#[derive(Clone)]
struct Shared {
    scene: Arc<Mutex<Scene>>,
    values: MotionValues,
    handle: Arc<Mutex<Option<DeclarativeMotionHandle>>>,
    dropped: Arc<AtomicU32>,
}

struct MotionApp {
    shared: Shared,
    enc: WireEncoder,
    out: Vec<u8>,
}

impl Drop for MotionApp {
    fn drop(&mut self) {
        self.shared.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl NvApp for MotionApp {
    fn create(_surface_id: SurfaceId) -> Self {
        unreachable!("built by the fixture")
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut scene = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
        self.out.clear();
        if !scene.changes.created.is_empty() || !scene.changes.touched.is_empty() || !scene.changes.removed.is_empty() {
            scene.renders += 1;
            let Scene { store, changes, .. } = &mut *scene;
            self.enc.encode(store, changes, &mut self.out);
            *changes = ChangeSet::default();
        }
        &self.out
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    /// Pending store edits ask for a render (as app state changed by an event handler would).
    fn poll_work(&mut self, _waker: &core::task::Waker) -> bool {
        let scene = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
        !scene.changes.created.is_empty() || !scene.changes.touched.is_empty() || !scene.changes.removed.is_empty()
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let handle = install_tick_hooks(hooks, self.shared.values).expect("install motion hooks");
        *self.shared.handle.lock().unwrap_or_else(PoisonError::into_inner) = Some(handle);
    }
}

struct Fixture {
    rt: SurfaceRuntime,
    shared: Shared,
    now: u64,
}

impl Fixture {
    fn new() -> Self {
        register();
        let shared = Shared {
            scene: Arc::default(),
            values: MotionValues::new(),
            handle: Arc::default(),
            dropped: Arc::default(),
        };
        let app = MotionApp { shared: shared.clone(), enc: WireEncoder::default(), out: Vec::new() };
        let rt = RuntimeBuilder::new()
            .surface_id(SurfaceId::ROOT)
            .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 })
            .app(Box::new(NvAppAdapter::new(app)))
            .build();
        Self { rt, shared, now: 0 }
    }

    fn edit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut scene = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
        let Scene { store, changes, .. } = &mut *scene;
        let mut tx = store.tx();
        let out = f(&mut tx);
        tx.commit_into(changes);
        out
    }

    fn frame(&mut self) -> TickDemand {
        self.now += 8;
        self.rt.tick_ex(DT, self.now).expect("tick").demand
    }

    fn view<R>(&self, f: impl FnOnce(&NvSceneView) -> R) -> R {
        let g = self.rt.acquire_scene().expect("scene");
        f(g.view())
    }

    fn prop<T: NvTable>(&self, node: NodeId, prop: Prop<T, f32>) -> f32 {
        self.view(|v| read_prop(v, node, prop).expect("prop"))
    }

    fn renders(&self) -> u32 {
        self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner).renders
    }

    #[track_caller]
    fn settle(&mut self) {
        assert!((0..2000).any(|_| self.frame() == TickDemand::Idle), "never settled");
    }

    fn handle(&self) -> DeclarativeMotionHandle {
        self.shared.handle.lock().unwrap_or_else(PoisonError::into_inner).clone().expect("hooks installed")
    }
}

fn card(tx: &mut Transaction<'_>) -> NodeId {
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
    tx.edit::<Visual>(n).opacity(0.0);
    tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
        TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
    ])));
    n
}

#[test]
fn attached_app_plays_transitions_and_settles_presence_exits() {
    let mut f = Fixture::new();
    assert!(f.shared.handle.lock().unwrap_or_else(PoisonError::into_inner).is_some(), "hooks installed at build");
    let n = f.edit(card);
    f.settle();
    f.edit(|tx| {
        tx.edit::<Visual>(n).opacity(1.0);
    });
    // The commit renders on the first frame and the fade starts from there.
    let mut seen = Vec::new();
    for _ in 0..12 {
        assert_eq!(f.frame(), TickDemand::NextFrame);
        seen.push(f.prop(n, Visual::OPACITY));
    }
    assert!(seen.windows(2).all(|w| w[1] >= w[0]), "fading in monotonically: {seen:?}");
    let last = seen[seen.len() - 1];
    assert!(last > 0.2 && last < 1.0, "mid-fade after 100 ms of a 200 ms fade: {seen:?}");
    f.settle();
    assert_eq!(f.prop(n, Visual::OPACITY), 1.0);

    let token = ExitToken::next();
    let settled = Arc::new(AtomicU32::new(0));
    let s = Arc::clone(&settled);
    on_exit_settled(token, move || {
        s.fetch_add(1, Ordering::SeqCst);
    });
    f.edit(|tx| {
        let exit = (MotionPose::new().opacity(0.0), TransitionSpec::all(100).easing(EasingCurve::Linear));
        write_presence_motion(tx, n, PresenceMotion { exit: Some(exit), exiting: Some(token), ..PresenceMotion::default() });
    });
    let _ = f.frame();
    assert!(is_exit_pending(token), "exit running");
    f.settle();
    assert!(!is_exit_pending(token), "the app image's registry got the report");
    assert_eq!(settled.load(Ordering::SeqCst), 1);
    assert_eq!(f.prop(n, Visual::OPACITY), 0.0, "exited pose held until the node goes");
}

#[test]
fn attached_app_plays_layout_projection() {
    let mut f = Fixture::new();
    let (col, rows) = f.edit(|tx| {
        let col = tx.create();
        tx.edit::<Layout>(col).width(Length::points(200.0)).height(Length::points(300.0));
        tx.edit::<Layout>(col).flex_direction(nativeview_abi::FlexDirection::Column);
        let rows: Vec<NodeId> = (0..3)
            .map(|_| {
                let r = tx.create();
                tx.edit::<Layout>(r).width(Length::points(200.0)).height(Length::points(40.0)).flex_shrink(0.0);
                write_layout_projection(tx, r, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
                r
            })
            .collect();
        tx.set_children(NodeId::ROOT, &[col]);
        tx.set_children(col, &rows);
        (col, rows)
    });
    f.settle();
    let before = f.view(|v| scene_rect(v, rows[2]).expect("rect").y);
    f.edit(|tx| {
        tx.set_children(col, &rows[1..]);
        tx.remove(rows[0]);
    });
    assert_eq!(f.frame(), TickDemand::NextFrame, "the move animates");
    let ty = |f: &Fixture| f.view(|v| read_prop(v, rows[2], Transform::TRANSLATE_Y).unwrap_or(0.0));
    let laid_out = f.view(|v| scene_rect(v, rows[2]).expect("rect").y);
    assert!((laid_out - (before - 40.0)).abs() < 1e-3, "layout moved up");
    assert!((ty(&f) - 40.0).abs() < 1e-3, "frame zero paints the old box: {}", ty(&f));
    for _ in 0..6 {
        let _ = f.frame();
    }
    let mid = ty(&f);
    assert!(mid > 0.0 && mid < 40.0, "gliding between the old and new box: {mid}");
    f.settle();
    assert_eq!(f.view(|v| read_prop(v, rows[2], Transform::TRANSLATE_Y).unwrap_or(0.0)), 0.0);
}

/// A held exit on `n` (presence exit to opacity 0 after fading in to 1).
fn held_exit(f: &mut Fixture) -> NodeId {
    let n = f.edit(card);
    f.settle();
    f.edit(|tx| {
        tx.edit::<Visual>(n).opacity(1.0);
    });
    f.settle();
    f.edit(|tx| {
        let exit = (MotionPose::new().opacity(0.0), TransitionSpec::all(50).easing(EasingCurve::Linear));
        write_presence_motion(tx, n, PresenceMotion { exit: Some(exit), exiting: Some(ExitToken::next()), ..PresenceMotion::default() });
    });
    f.settle();
    assert_eq!(f.prop(n, Visual::OPACITY), 0.0, "exit held");
    n
}

/// `scrub_shared` / `release_shared` / `cancel_exit` from app code (a gesture handler) apply on
/// the woken frame with no store commit, and the hook goes idle again instead of asking for
/// frames until some commit arrives.
#[test]
fn handle_commands_apply_without_a_commit_and_go_idle() {
    let mut f = Fixture::new();
    let layout_id = |tx: &mut Transaction<'_>, n: NodeId| {
        let spec = LayoutProjection { layout_id: Key64::of("card"), ..LayoutProjection::new(LayoutAnimMode::None) };
        write_layout_projection(tx, n, Some(spec));
    };
    let thumb = f.edit(|tx| {
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
        layout_id(tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        n
    });
    f.settle();
    let hero = f.edit(|tx| {
        tx.remove(thumb);
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(300.0)).height(Length::points(200.0));
        layout_id(tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        n
    });
    assert_eq!(f.frame(), TickDemand::NextFrame, "the shared element flies");
    let renders = f.renders();
    let scale = |f: &Fixture| f.view(|v| read_prop(v, hero, Transform::SCALE_X).unwrap_or(1.0));

    f.handle().scrub_shared(Key64::of("card"), 0.25, (0.0, 0.0));
    let _ = f.frame();
    let scrubbed = scale(&f);
    assert!(scrubbed < 0.9, "posed a quarter of the way from the 100 dp thumb: {scrubbed}");
    for _ in 0..3 {
        let _ = f.frame();
        assert_eq!(scale(&f), scrubbed, "held at the scrubbed pose");
    }

    f.handle().release_shared(Key64::of("card"), 0.0, 0.0, true);
    assert_eq!(f.frame(), TickDemand::NextFrame, "the release springs");
    f.settle();
    assert_eq!(scale(&f), 1.0, "landed on the hero's own box");

    let n = held_exit(&mut f);
    let renders_before_cancel = f.renders();
    f.handle().cancel_exit(n);
    let _ = f.frame();
    assert_eq!(f.prop(n, Visual::OPACITY), 1.0, "authored opacity restored");
    f.settle();
    assert_eq!(f.renders() - renders_before_cancel, 0, "no store commit for the cancel");
    assert!(renders > 0);
}

/// `trigger_exit` reads the node's authored targets, so over the C ABI it waits for the next
/// commit without asking for frames meanwhile; a `cancel_exit` queued after it keeps its order.
#[test]
fn store_commands_wait_for_the_next_commit_without_spinning() {
    let mut f = Fixture::new();
    let n = f.edit(card);
    f.settle();
    f.edit(|tx| {
        tx.edit::<Visual>(n).opacity(1.0);
    });
    f.settle();
    let fade_out = MotionPose::new().opacity(0.0);
    f.handle().trigger_exit(n, fade_out);
    assert_eq!(f.frame(), TickDemand::Idle, "no frames until a commit can apply the exit");
    assert_eq!(f.prop(n, Visual::OPACITY), 1.0);
    // Any commit applies it.
    let other = f.edit(|tx| {
        let o = tx.create();
        tx.edit::<Layout>(o).width(Length::points(20.0)).height(Length::points(20.0));
        tx.set_children(NodeId::ROOT, &[n, o]);
        o
    });
    f.settle();
    assert_eq!(f.prop(n, Visual::OPACITY), 0.0, "exited on the commit");

    f.handle().cancel_exit(n);
    let _ = f.frame();
    assert_eq!(f.prop(n, Visual::OPACITY), 1.0, "cancelled without a commit");
    f.handle().trigger_exit(n, fade_out);
    f.handle().cancel_exit(n);
    assert_eq!(f.frame(), TickDemand::Idle, "both wait for the commit");
    f.edit(|tx| {
        tx.edit::<Layout>(other).width(Length::points(10.0));
    });
    f.settle();
    assert_eq!(f.prop(n, Visual::OPACITY), 1.0, "the later cancel still wins");
}

#[test]
fn motion_value_animated_from_app_code_wakes_the_idle_runtime_without_a_commit() {
    let mut f = Fixture::new();
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    f.rt.wake_bridge().set_sink(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let n = f.edit(card);
    f.settle();
    let values = f.shared.values;
    let x = values.create(0.0);
    values.bind(n, MotionChannel::TranslateX, x);
    f.settle();
    let renders = f.renders();

    let before = wakes.load(Ordering::SeqCst);
    // E.g. `Timeline::play()` from a button handler on another thread.
    std::thread::spawn(move || x.animate(with_timing(100.0, 200, EasingCurve::Linear))).join().expect("thread");
    assert!(wakes.load(Ordering::SeqCst) > before, "animate woke the host");
    let mut last = 0.0;
    for _ in 0..10 {
        assert_eq!(f.frame(), TickDemand::NextFrame);
        let tx = f.prop(n, Transform::TRANSLATE_X);
        assert!(tx > last, "moving: {last} -> {tx}");
        last = tx;
    }
    f.settle();
    assert_eq!(f.prop(n, Transform::TRANSLATE_X), 100.0);
    assert_eq!(f.renders(), renders, "no store commit or app render");
}

#[test]
fn active_frames_of_both_hooks_allocate_nothing() {
    let mut f = Fixture::new();
    let n = f.edit(card);
    f.settle();
    let values = f.shared.values;
    let x = values.create(0.0);
    values.bind(n, MotionChannel::TranslateX, x);
    f.edit(|tx| {
        tx.edit::<Visual>(n).opacity(1.0);
    });
    x.animate(with_timing(100.0, 2000, EasingCurve::Linear));
    for _ in 0..8 {
        let _ = f.frame();
    }
    let (_, allocs) = count_allocs(|| {
        for _ in 0..12 {
            assert_eq!(f.frame(), TickDemand::NextFrame);
        }
    });
    assert_eq!(allocs, 0, "120 Hz frames with a transition and a motion value");
}

#[test]
fn detaching_the_app_removes_both_hooks_and_unbinds_the_values_waker() {
    let mut f = Fixture::new();
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    f.rt.wake_bridge().set_sink(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let n = f.edit(card);
    f.settle();
    let values = f.shared.values;
    let x = values.create(0.0);
    values.bind(n, MotionChannel::TranslateX, x);
    f.settle();
    f.rt.detach_app().expect("detach");
    assert_eq!(f.shared.dropped.load(Ordering::SeqCst), 1);
    let before = wakes.load(Ordering::SeqCst);
    x.animate(with_timing(50.0, 100, EasingCurve::Linear));
    assert_eq!(wakes.load(Ordering::SeqCst), before, "a destroyed hook's waker is never called");
    assert_eq!(f.frame(), TickDemand::Idle, "no hook left to drive");
}

#[test]
fn semantic_colors_rect_glide_and_c_abi_commit_flags_snap_on_suppress() {
    use nativeview_abi::{
        ColorRgba, NvCommitView, NvLayoutRect, NV_BOX_KIND_BOX, NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS,
    };
    use nativeview_engine::{AppTickHook, FrameTickHook, ScenePublishOverrides};
    use nativeview_motion::{DeclarativeMotionTickHook, TransitionProperty, TransitionSpec, Transitions};
    use nativeview_store::{
        ChangeSet, NodeId, NodeStore, SemanticColorBindings, SemanticColorSlot, SEMANTIC_COLOR_COUNT,
    };
    use nativeview_tables::tables::Responsive;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut pal_a = [ColorRgba::BLACK; SEMANTIC_COLOR_COUNT];
    pal_a[0] = ColorRgba::rgb(20, 40, 200);
    let mut pal_b = [ColorRgba::BLACK; SEMANTIC_COLOR_COUNT];
    pal_b[0] = ColorRgba::rgb(220, 60, 30);

    let (node, pid) = {
        let mut tx = store.tx();
        let pid = tx.set_root_token_palette(pal_a);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.set_semantic_colors(
            n,
            SemanticColorBindings { background: SemanticColorSlot::role(0), ..Default::default() },
        );
        tx.edit::<Responsive>(n).anchor_target("t0");
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::BackgroundColor, 200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Inset, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (n, pid)
    };

    let mut hook = DeclarativeMotionTickHook::new();
    assert_eq!(FrameTickHook::on_commit(&mut hook, &store, &changes), TickDemand::Idle);
    // Start a rect glide via layout change (indexed by `node.index()`).
    let cap = node.index() + 1;
    let mut r0 = vec![NvLayoutRect::default(); cap];
    let mut r1 = vec![NvLayoutRect::default(); cap];
    let kinds = vec![NV_BOX_KIND_BOX; cap];
    r0[node.index()] = NvLayoutRect { x: 0.0, y: 0.0, width: 40.0, height: 20.0 };
    r1[node.index()] = NvLayoutRect { x: 80.0, y: 0.0, width: 40.0, height: 20.0 };
    let _ = FrameTickHook::on_layout(&mut hook, &store, &r0, &kinds, 0);
    assert_eq!(FrameTickHook::on_layout(&mut hook, &store, &r1, &kinds, 0), TickDemand::NextFrame);

    // Unsuppressed semantic palette flip must detect resolved TokenTable color change and animate!
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(pid, pal_b));
        tx.commit_into(&mut changes);
    }
    assert_eq!(FrameTickHook::on_commit(&mut hook, &store, &changes), TickDemand::NextFrame);
    assert_eq!(hook.active_node_count(), 1);

    // Suppressed palette flip must snap BOTH semantic color transition AND active rect glide!
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(pid, pal_a));
        tx.suppress_transitions();
        tx.commit_into(&mut changes);
    }
    assert_eq!(FrameTickHook::on_commit(&mut hook, &store, &changes), TickDemand::Idle);
    assert_eq!(hook.active_node_count(), 0);
    let mut ov = ScenePublishOverrides::default();
    FrameTickHook::collect_publish_overrides(&mut hook, &mut ov);
    assert!(ov.settled_visual.contains(&node), "visual transition must settle on suppress");
    assert!(ov.settled_rect.contains(&node), "active rect glide must settle on suppress");

    // Verify C-ABI `AppTickHook::on_commit` forwards `NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS`.
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(pid, pal_b));
        tx.commit_into(&mut changes);
    }
    assert_eq!(FrameTickHook::on_commit(&mut hook, &store, &changes), TickDemand::NextFrame);
    let mut tables = Vec::new();
    let mut dirty_buf = Vec::new();
    let empty_ch = ChangeSet::default();
    store.publish_table_views(&empty_ch, &mut tables, &mut dirty_buf);
    let rows = store.node_rows();
    let commit_view = NvCommitView {
        node_capacity: rows.len() as u32,
        table_count: tables.len() as u32,
        created_count: 0,
        touched_count: 0,
        removed_count: 0,
        flags: NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS,
        rows: rows.as_ptr().cast(),
        tables: tables.as_ptr(),
        created: core::ptr::null(),
        touched: core::ptr::null(),
        removed: core::ptr::null(),
        resource_ctx: core::ptr::null_mut(),
        resource_payload: None,
    };
    // SAFETY: `commit_view` pointers reference live slices for this synchronous call.
    assert_eq!(unsafe { AppTickHook::on_commit(&mut hook, &commit_view) }, TickDemand::Idle);
    assert_eq!(hook.active_node_count(), 0, "C-ABI suppress flag must snap active transitions");
}
