//! Adversarial review parity & edge-case tests for declarative scroll-driven animations:
//! - C-ABI `nv_motion_install_declarative_hook` end-to-end scroll-driven evaluation + 0-alloc proof
//! - `DeclarativeMotionHandle::set_reduced_motion` when `active_slots` is empty
//! - `:hover` / `StyleCascade` `Transform` channel preservation alongside scroll `TranslateY`
//! - RTL horizontal scroll containers (`scroll_x` in `[-max_x, 0.0]`, left-overflowing children)
//! - Inverted `NearestScroll` insets (`start_inset + end_inset >= max_scroll`)
//! - Padding-box `ViewTimeline` scrollport (`Visual::border_width`)
//! - Cascaded scroll-container (`@media` / `StateRules`) & `Display::Contents` predicates

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NvBufferSlice, NvRuntimeApi,
    NvRuntimeConfig, NvRuntimeHandle, NvRuntimeStatus, NvSceneView, NvTickOutcome, SurfaceId,
    TimestampUs, ValidatedEvents, NV_POINTER_TYPE_MOUSE, NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::{AppFrame, RuntimeApp, TickPriority, Viewport};
use nativeview_motion::{
    nv_motion_install_declarative_hook, write_scroll_animations, DeclarativeMotionTickHook,
    ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource, ViewTimelineRange,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaEnv, MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Interaction, Layout, Overflow, Responsive, ResponsiveRules,
    Scroll, ScrollAxes, StateRules, Transform, Visual,
};
use nativeview_test_support::count_allocs;
use nv_runtime::RuntimeBuilder;

use crate::common::{read_prop, submit_delta};

fn with_scene(rt: &nv_runtime::SurfaceRuntime, f: impl FnOnce(&NvSceneView)) {
    let guard = rt.acquire_scene().expect("acquire_scene");
    f(guard.view());
}

struct CAbiRuntime {
    api: &'static NvRuntimeApi,
    handle: NvRuntimeHandle,
}

impl CAbiRuntime {
    fn new(width: f32, height: f32) -> Self {
        let ptr = nv_runtime::nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
        assert!(!ptr.is_null());
        // SAFETY: `nv_runtime_get_interface` returns a valid `'static` table.
        let api = unsafe { &*ptr };
        let cfg = NvRuntimeConfig {
            surface_id: 1,
            width,
            height,
            scale_factor: 1.0,
            flags: 0,
            _reserved: 0,
        };
        // SAFETY: `cfg` is initialized and `api.create` is a valid C-ABI entry point.
        let handle = unsafe { (api.create)(&raw const cfg) };
        assert!(!handle.is_null());
        Self { api, handle }
    }

    fn install_motion(&self) -> u64 {
        let mut hook_id = 0u64;
        // SAFETY: `self.api`, `self.handle`, and `&raw mut hook_id` are valid.
        let rc =
            unsafe { nv_motion_install_declarative_hook(self.api, self.handle, &raw mut hook_id) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());
        assert_ne!(hook_id, 0);
        hook_id
    }

    fn submit_delta(&self, store: &NodeStore, changes: &ChangeSet, enc: &mut WireEncoder, buf: &mut Vec<u8>) {
        buf.clear();
        enc.encode(store, changes, buf);
        // SAFETY: `self.handle` is live and `buf` lives for the call.
        let rc = unsafe { (self.api.submit_nv02)(self.handle, NvBufferSlice::from_slice(buf)) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());
    }

    fn scroll_by(&self, node: NodeId, dx: f32, dy: f32) -> (f32, f32) {
        let mut ox = 0.0f32;
        let mut oy = 0.0f32;
        // SAFETY: `self.handle` is live and out pointers are valid.
        let rc = unsafe { (self.api.scroll_by)(self.handle, node, dx, dy, &raw mut ox, &raw mut oy) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());
        (ox, oy)
    }

    fn tick_ex(&self, dt_s: f32, now_ms: u64) -> NvTickOutcome {
        let mut out = NvTickOutcome::default();
        // SAFETY: `self.handle` is live and `out` is writable.
        let rc = unsafe { (self.api.tick_ex)(self.handle, dt_s, now_ms, &raw mut out) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());
        out
    }

    fn set_reduced_motion(&self, reduced: bool) {
        // SAFETY: `self.handle` is live.
        let rc = unsafe { (self.api.set_reduced_motion)(self.handle, u32::from(reduced)) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());
    }

    fn with_scene<R>(&self, f: impl FnOnce(&NvSceneView) -> R) -> R {
        let mut view = NvSceneView::default();
        // SAFETY: `self.handle` is live.
        assert_eq!(unsafe { (self.api.scene_acquire)(self.handle, &raw mut view) }, NvRuntimeStatus::Ok.as_i32());
        let res = f(&view);
        // SAFETY: Balances the matching `scene_acquire` on `self.handle`.
        let rc_rel = unsafe { (self.api.scene_release)(self.handle) };
        assert_eq!(rc_rel, NvRuntimeStatus::Ok.as_i32());
        res
    }
}

impl Drop for CAbiRuntime {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: Destroy once on drop.
            unsafe { (self.api.destroy)(self.handle) };
        }
    }
}

#[test]
fn c_abi_declarative_hook_drives_scroll_animations_end_to_end_with_zero_allocs() {
    let rt = CAbiRuntime::new(400.0, 200.0);
    let _hook_id = rt.install_motion();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let (scroller, hero, bar) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let hero = tx.create();
        tx.edit::<Layout>(hero)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(hero).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            hero,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::nearest_scroll(false),
                    1.0,
                    0.2,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    -80.0,
                ),
            ],
        );

        let bar = tx.create();
        tx.edit::<Layout>(bar)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);
        write_scroll_animations(
            &mut tx,
            bar,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::ScaleX,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                1.0,
            )
            .reduced_motion_instant(false)],
        );

        tx.set_children(sc, &[hero, bar]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, hero, bar)
    };
    rt.submit_delta(&store, &changes, &mut enc, &mut buf);

    // Midpoint scroll (400 / 800 = 0.5): opacity = 0.6, translate_y = -40, bar scale_x = 0.5.
    rt.scroll_by(scroller, 0.0, 400.0);
    let _ = rt.tick_ex(1.0 / 60.0, 16);
    rt.with_scene(|view| {
        assert!((read_prop(view, hero, Visual::OPACITY).unwrap() - 0.6).abs() < 1e-3);
        assert!((read_prop(view, hero, Transform::TRANSLATE_Y).unwrap() - (-40.0)).abs() < 1e-3);
        assert!((read_prop(view, bar, Transform::SCALE_X).unwrap() - 0.5).abs() < 1e-3);
    });

    // Warm up then prove 0 steady-state allocations over C-ABI scroll ticks.
    rt.scroll_by(scroller, 0.0, 10.0);
    let _ = rt.tick_ex(1.0 / 60.0, 32);
    let (_, allocs) = count_allocs(|| {
        for i in 0..16u64 {
            rt.scroll_by(scroller, 0.0, 10.0);
            let _ = rt.tick_ex(1.0 / 60.0, 48 + i * 16);
        }
    });
    assert_eq!(allocs, 0, "C-ABI scroll-driven ticks must allocate 0 bytes in steady state");

    // Reduced motion over C-ABI disables hero while keeping opt-out bar active.
    rt.set_reduced_motion(true);
    let _ = rt.tick_ex(1.0 / 60.0, 400);
    rt.with_scene(|view| {
        assert!((read_prop(view, hero, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
        assert!((read_prop(view, bar, Transform::SCALE_X).unwrap() - (570.0 / 800.0)).abs() < 1e-2);
    });
}

#[test]
fn declarative_handle_set_reduced_motion_updates_scroll_animations_when_idle() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 })
        .build();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let (scroller, card) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let card = tx.create();
        tx.edit::<Layout>(card).width(Length::points(400.0)).height(Length::points(1000.0)).flex_shrink(0.0);
        tx.edit::<Visual>(card).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            card,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                1.0,
                0.2,
            )],
        );
        tx.set_children(sc, &[card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, card)
    };
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);
    rt.scroll_by(scroller, 0.0, 400.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 16).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, card, Visual::OPACITY).unwrap() - 0.6).abs() < 1e-3);
    });

    // Toggle reduced motion through `DeclarativeMotionHandle` while NO timed transitions run.
    handle.set_reduced_motion(true);
    let outcome = rt.tick_ex(1.0 / 60.0, 32).unwrap();
    assert!(outcome.changed, "handle.set_reduced_motion(true) must republish scene");
    with_scene(&rt, |v| {
        assert!((read_prop(v, card, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
    });

    // Toggle back to full motion via handle -> immediately restores midpoint opacity 0.6.
    handle.set_reduced_motion(false);
    let outcome = rt.tick_ex(1.0 / 60.0, 48).unwrap();
    assert!(outcome.changed, "handle.set_reduced_motion(false) must republish scene");
    with_scene(&rt, |v| {
        assert!((read_prop(v, card, Visual::OPACITY).unwrap() - 0.6).abs() < 1e-3);
    });
}

#[test]
fn hover_scale_cascade_is_preserved_alongside_scroll_translate_y() {
    struct DirectApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
    }
    impl RuntimeApp for DirectApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if core::mem::take(&mut self.dirty) {
                AppFrame::Direct { changes: &self.changes }
            } else {
                AppFrame::Clean
            }
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, card) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let card = tx.create();
        tx.edit::<Layout>(card).width(Length::points(400.0)).height(Length::points(1000.0)).flex_shrink(0.0);
        tx.edit::<Transform>(card).origin_x(0.25).origin_y(0.75);
        let mut hover_patch = RowPatch::new();
        hover_patch
            .set(Transform::SCALE_X, 1.1)
            .set(Transform::SCALE_Y, 1.1);
        tx.edit::<Interaction>(card)
            .state_rules(Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                hover_patch,
            )])));
        write_scroll_animations(
            &mut tx,
            card,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::TranslateY,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                -80.0,
            )],
        );
        tx.set_children(sc, &[card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, card)
    };

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 })
        .build();
    rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");
    rt.attach_app(Box::new(DirectApp { store, changes, dirty: true }))
        .expect("attach");
    rt.tick_ex(1.0 / 60.0, 0).unwrap();

    // Hover over card + scroll to midpoint (400 / 800 = 0.5 -> translate_y = -40).
    let mut ev = EventBatchBuf::new();
    ev.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1_000), event: InteractionEvent::PointerMove, x: 50.0, y: 50.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    rt.dispatch_events(ev.as_validated()).unwrap();
    rt.scroll_by(scroller, 0.0, 400.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 16).unwrap();

    with_scene(&rt, |v| {
        assert!((read_prop(v, card, Transform::TRANSLATE_Y).unwrap() - (-40.0)).abs() < 1e-3);
        assert!(
            (read_prop(v, card, Transform::SCALE_X).unwrap() - 1.1).abs() < 1e-3,
            ":hover scale_x must survive scroll TranslateY"
        );
        assert!(
            (read_prop(v, card, Transform::SCALE_Y).unwrap() - 1.1).abs() < 1e-3,
            ":hover scale_y must survive scroll TranslateY"
        );
        assert!((read_prop(v, card, Transform::ORIGIN_X).unwrap() - 0.25).abs() < 1e-4);
        assert!((read_prop(v, card, Transform::ORIGIN_Y).unwrap() - 0.75).abs() < 1e-4);
    });

    // Enabling reduced motion disables scroll TranslateY while keeping `:hover { scale(1.1) }` intact!
    rt.set_reduced_motion(true).unwrap();
    rt.tick_ex(1.0 / 60.0, 32).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, card, Transform::TRANSLATE_Y).unwrap() - 0.0).abs() < 1e-3);
        assert!((read_prop(v, card, Transform::SCALE_X).unwrap() - 1.1).abs() < 1e-3);
        assert!((read_prop(v, card, Transform::SCALE_Y).unwrap() - 1.1).abs() < 1e-3);
    });
}

#[test]
fn rtl_horizontal_scroll_inverted_insets_padding_box_and_cascaded_scroller() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let (rtl_sc, rtl_item, inv_item, bordered_sc, bordered_item, media_sc, media_item) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);

        // 1. RTL horizontal scroller (viewport 200, content 600 -> max_x = 400, scroll_x in [-400, 0]).
        let rtl_sc = tx.create();
        tx.edit::<Layout>(rtl_sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .direction(Direction::Rtl)
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(rtl_sc).axes(ScrollAxes::Horizontal);
        let rtl_item = tx.create();
        tx.edit::<Layout>(rtl_item)
            .width(Length::points(600.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(rtl_item).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            rtl_item,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(true),
                0.0,
                1.0,
            )],
        );
        // Inverted insets: start_inset(300) + end_inset(300) > max_x(400) -> must stay 0.0.
        let inv_item = tx.create();
        tx.edit::<Layout>(inv_item)
            .width(Length::points(0.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(inv_item).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            inv_item,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll_with_insets(true, 300.0, 300.0),
                0.2,
                0.9,
            )],
        );
        tx.set_children(rtl_sc, &[rtl_item, inv_item]);

        // 2. Bordered vertical scroller (200px tall with 20px border -> 160px padding-box scrollport!).
        let bordered_sc = tx.create();
        tx.edit::<Layout>(bordered_sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(bordered_sc).border_width(20.0);
        tx.edit::<Scroll>(bordered_sc).axes(ScrollAxes::Vertical);
        let b_top = tx.create();
        tx.edit::<Layout>(b_top).width(Length::points(360.0)).height(Length::points(320.0)).flex_shrink(0.0);
        let bordered_item = tx.create();
        tx.edit::<Layout>(bordered_item).width(Length::points(360.0)).height(Length::points(80.0)).flex_shrink(0.0);
        tx.edit::<Visual>(bordered_item).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            bordered_item,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::view(false, ViewTimelineRange::Entry),
                0.0,
                1.0,
            )],
        );
        let b_bot = tx.create();
        tx.edit::<Layout>(b_bot).width(Length::points(360.0)).height(Length::points(320.0)).flex_shrink(0.0);
        tx.set_children(bordered_sc, &[b_top, bordered_item, b_bot]);

        // 3. Cascaded scroll container via `@media (min-width: 300px)` + `Display::Contents` child wrapper!
        let media_sc = tx.create();
        tx.edit::<Layout>(media_sc)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mut sc_patch = RowPatch::new();
        sc_patch.set(Visual::OVERFLOW_Y, Overflow::Auto);
        tx.edit::<Responsive>(media_sc)
            .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule::new(
                MediaQuery::min_width(300),
                sc_patch,
            )])));
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        let media_item = tx.create();
        tx.edit::<Layout>(media_item).width(Length::points(400.0)).height(Length::points(500.0)).flex_shrink(0.0);
        tx.edit::<Visual>(media_item).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            media_item,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                1.0,
            )],
        );
        tx.set_children(wrapper, &[media_item]);
        tx.set_children(media_sc, &[wrapper]);

        tx.set_children(NodeId::ROOT, &[rtl_sc, bordered_sc, media_sc]);
        tx.commit_into(&mut changes);
        (rtl_sc, rtl_item, inv_item, bordered_sc, bordered_item, media_sc, media_item)
    };
    rt.set_media_env(MediaEnv { width_pt: 400.0, height_pt: 300.0, ..MediaEnv::default() }).unwrap();
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);

    // RTL scroll left by -200 (midpoint of [-400, 0]): progress = 0.5; inverted insets stays 0.0 -> opacity 0.2.
    let (sx, _) = rt.scroll_by(rtl_sc, -200.0, 0.0).unwrap();
    assert!((sx - (-200.0)).abs() < 1e-2, "RTL scroll_x should clamp negative: {sx}");
    rt.tick_ex(1.0 / 60.0, 16).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, rtl_item, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-2);
        assert!(
            (read_prop(v, inv_item, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-2,
            "inverted insets must stay at progress 0.0"
        );
    });

    // Padding-box scrollport (vp_h = 200 - 40 = 160): item at local y = 320 (relative to padding-box top)
    // enters at scroll_y = 320 - 160 = 160 and finishes entry at scroll_y = 240 -> midpoint 200 = 0.5!
    // (Without border subtraction vp_h=200 would give progress = 1.0 at scroll_y = 200!)
    rt.scroll_by(bordered_sc, 0.0, 200.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 32).unwrap();
    with_scene(&rt, |v| {
        let op = read_prop(v, bordered_item, Visual::OPACITY).unwrap();
        assert!(
            (op - 0.5).abs() < 1e-2,
            "ViewTimeline must use padding-box scrollport (border_width subtracted), got {op}"
        );
    });

    // Cascaded `@media` scroll container + `Display::Contents` wrapper (content 500, vp 100 -> max 400).
    rt.scroll_by(media_sc, 0.0, 200.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 48).unwrap();
    with_scene(&rt, |v| {
        let op = read_prop(v, media_item, Visual::OPACITY).unwrap();
        assert!(
            (op - 0.5).abs() < 1e-2,
            "cascaded @media scroller + display:contents extent must evaluate to 0.5, got {op}"
        );
    });
}
