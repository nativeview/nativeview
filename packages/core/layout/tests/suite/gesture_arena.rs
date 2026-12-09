//! Core gesture arena conformance (`scene::pointer::gesture`, Rank 5 P5b) through
//! `LaidOutScene::resolve_pointer` / `tick_gestures`: tap vs scroll drag vs nested scroll vs long
//! press vs capture, `touch-action`, the mouse's W3C click rules, multi-pointer, cancel, and a
//! zero-allocation steady state. Every case drives raw samples exactly as hosts send them.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, ScrollEvent, SurfaceId, TimestampUs,
    NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerOutcomeFlags as O, PointerResolution, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::{
    core_realization_order, Interaction, Layout, PointerCaptureMode, Position, Scroll, ScrollAxes, TouchAction,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{
    ContextMenu, GotPointerCapture as Got, LostPointerCapture as Lost, PointerCancel as Cancel,
    PointerDown as Down, PointerEnter as Enter, PointerLeave as Leave, PointerMove as Move, PointerUp as Up,
    Press,
};

const S: SurfaceId = SurfaceId::new(1, 0);

/// ```text
/// root 800×600
/// ├─ list   (0,0) 300×600, vertical scroll, content 1000 tall
/// │  ├─ button  (0,0)   300×100  Press
/// │  ├─ carousel (0,100) 300×100 horizontal scroll, content 900 wide ── slide (0,0) 900×100
/// │  ├─ menu    (0,200) 300×100  ContextMenu (long press)
/// │  ├─ panx    (0,300) 300×100  touch-action: pan-x
/// │  ├─ slider  (0,400) 300×50   capture_on_primary_down
/// │  └─ filler  (0,900) 300×100
/// └─ outside (400,0) 100×100 Press, ContextMenu
/// ```
struct Fx {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    list: NodeId,
    button: NodeId,
    carousel: NodeId,
    slide: NodeId,
    menu: NodeId,
    panx: NodeId,
    slider: NodeId,
    outside: NodeId,
    out: EventBatchBuf,
    raw: EventBatchBuf,
}

fn listeners() -> EventSet<InteractionEvent> {
    [Down, Move, Up, Enter, Leave, Cancel, Got, Lost, Press, ContextMenu].into_iter().fold(EventSet::default(), EventSet::with)
}

fn boxed(tx: &mut nativeview_store::Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    id
}

impl Fx {
    fn new() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(800.0)).height(Length::points(600.0));
        let list = boxed(&mut tx, 0.0, 0.0, 300.0, 600.0);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical).listeners(EventSet::default().with(ScrollEvent::Scroll));
        let button = boxed(&mut tx, 0.0, 0.0, 300.0, 100.0);
        tx.edit::<Interaction>(button).listeners([Down, Move, Up, Cancel, Got, Lost, Press].into_iter().fold(EventSet::default(), EventSet::with));
        let carousel = boxed(&mut tx, 0.0, 100.0, 300.0, 100.0);
        tx.edit::<Scroll>(carousel).axes(ScrollAxes::Horizontal);
        let slide = boxed(&mut tx, 0.0, 0.0, 900.0, 100.0);
        tx.edit::<Interaction>(slide).listeners(listeners());
        tx.set_children(carousel, &[slide]);
        let menu = boxed(&mut tx, 0.0, 200.0, 300.0, 100.0);
        tx.edit::<Interaction>(menu).listeners(listeners());
        let panx = boxed(&mut tx, 0.0, 300.0, 300.0, 100.0);
        tx.edit::<Interaction>(panx).listeners(listeners()).touch_action(TouchAction::PAN_X);
        let slider = boxed(&mut tx, 0.0, 400.0, 300.0, 50.0);
        tx.edit::<Interaction>(slider).listeners(listeners()).capture_mode(PointerCaptureMode::OnPrimaryDown);
        let filler = boxed(&mut tx, 0.0, 900.0, 300.0, 100.0);
        tx.set_children(list, &[button, carousel, menu, panx, slider, filler]);
        let outside = boxed(&mut tx, 400.0, 0.0, 100.0, 100.0);
        tx.edit::<Interaction>(outside).listeners(listeners());
        tx.set_children(NodeId::ROOT, &[list, outside]);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self {
            store,
            scene,
            list,
            button,
            carousel,
            slide,
            menu,
            panx,
            slider,
            outside,
            out: EventBatchBuf::with_capacity(16, 64),
            raw: EventBatchBuf::with_capacity(1, 0),
        }
    }

    /// One raw sample of pointer `(ty, id)` at event time `ms`.
    fn send(&mut self, kind: InteractionEvent, ty: u8, id: u32, ms: u64, x: f32, y: f32) -> PointerResolution {
        self.raw.clear();
        self.out.clear();
        self.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(ms * 1_000), event: kind, x, y, pointer_id: id, buttons: 0, pointer_type: ty, flags: EventFlags::EMPTY });
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        self.scene.resolve_pointer(&self.store, &ev, &mut self.out).expect("raw pointer sample")
    }

    fn touch(&mut self, kind: InteractionEvent, ms: u64, x: f32, y: f32) -> PointerResolution {
        self.send(kind, NV_POINTER_TYPE_TOUCH, 3, ms, x, y)
    }

    fn tick(&mut self, now_ms: u64) -> PointerResolution {
        self.out.clear();
        self.scene.tick_gestures(&self.store, S, now_ms, &mut self.out)
    }

    fn kinds(&self) -> Vec<(Option<InteractionEvent>, NodeId)> {
        self.out.as_validated().iter().filter(|e| e.interaction().is_some()).map(|e| (e.interaction(), e.node())).collect()
    }

    /// `ScrollEvent::Scroll` reports `(node, y)` of the last batch.
    fn scrolls(&self) -> Vec<(NodeId, f32)> {
        self.out.as_validated().iter().filter(|e| e.interaction().is_none()).map(|e| (e.node(), e.y())).collect()
    }

    fn offset(&self, id: NodeId) -> (f32, f32) {
        self.scene.scroll_offset(id)
    }

    fn active(&self, id: NodeId) -> bool {
        self.scene.interaction_state(id).contains(InteractionState::ACTIVE)
    }
}

#[test]
fn tap_within_slop_presses_and_never_scrolls() {
    let mut f = Fx::new();
    let r = f.touch(Down, 0, 50.0, 50.0);
    assert!(!r.outcome.intersects(O::KEEP_STREAM));
    assert!(f.active(f.button));
    let r = f.touch(Move, 16, 55.0, 45.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.button)]);
    f.touch(Up, 32, 55.0, 45.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "{:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    assert_eq!(f.scene.gesture_demand(0), TickDemand::Idle);
}

#[test]
fn vertical_drag_takes_the_pointer_over_and_scrolls_from_the_slop() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    assert!(f.active(f.button));
    let r = f.touch(Move, 16, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED) && r.scrolled && r.changed, "{r:?}");
    // W3C: the UA took over panning: `pointercancel` (+ the implicit touch capture's loss).
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)]);
    assert!(!f.active(f.button));
    // 20 px of travel, 8 inside the slop: the content follows the finger from the slop on.
    assert_eq!(f.offset(f.list), (0.0, 12.0));
    assert_eq!(f.scrolls(), [(f.list, 12.0)]);
    let r = f.touch(Move, 32, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().is_empty(), "the app no longer sees the pointer: {:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    let r = f.touch(Up, 48, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().is_empty(), "no Press after a takeover: {:?}", f.kinds());
    // The pointer ended: a new tap works again.
    f.touch(Down, 500, 50.0, 50.0);
    f.touch(Up, 510, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn nested_scroll_is_decided_once_by_the_dominant_axis() {
    let mut f = Fx::new();
    // Horizontal swipe on the carousel: the inner horizontal scroller takes it.
    f.touch(Down, 0, 200.0, 150.0);
    f.touch(Move, 16, 170.0, 152.0);
    // W3C: `pointercancel`, `lostpointercapture`, then the touch's boundary `pointerleave`.
    assert_eq!(f.kinds(), [(Some(Cancel), f.slide), (Some(Lost), f.slide), (Some(Leave), f.slide)]);
    // The travel past the 8 px slop along the 2-D path, projected on x.
    let x = f.offset(f.carousel).0;
    assert!((x - 22.0).abs() < 0.05, "{x}");
    // Turning vertical mid-gesture never re-arbitrates: the list stays put.
    f.touch(Move, 32, 170.0, 100.0);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 48, 170.0, 100.0);
    // Vertical swipe on the carousel: it cannot pan vertically, the list chain does.
    f.touch(Down, 100, 200.0, 150.0);
    f.touch(Move, 116, 200.0, 120.0);
    assert!(f.kinds().contains(&(Some(Cancel), f.slide)));
    assert_eq!(f.offset(f.list), (0.0, 22.0));
    assert_eq!(f.offset(f.carousel).0, x);
    f.touch(Up, 132, 200.0, 120.0);
}

#[test]
fn a_chain_that_cannot_consume_leaves_the_pointer_to_the_app_and_drops_the_tap() {
    let mut f = Fx::new();
    // The list is at the top: pulling down cannot scroll it.
    f.touch(Down, 0, 50.0, 50.0);
    let r = f.touch(Move, 16, 50.0, 90.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.button)]);
    assert!(!f.active(f.button), "the tap stopped being one");
    f.touch(Up, 32, 50.0, 90.0);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(Press)), "{:?}", f.kinds());
    assert!(f.kinds().contains(&(Some(Up), f.button)));
}

#[test]
fn touch_action_restricts_the_pan_axes() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 350.0);
    let r = f.touch(Move, 16, 50.0, 320.0);
    assert!(!r.outcome.contains(O::CONSUMED), "pan-x forbids the vertical pan");
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    assert_eq!(f.kinds(), [(Some(Move), f.panx)]);
    f.touch(Up, 32, 50.0, 320.0);
}

#[test]
fn a_capture_owner_wins_eagerly_and_is_never_taken_over() {
    let mut f = Fx::new();
    let r = f.touch(Down, 0, 50.0, 420.0);
    assert!(r.outcome.contains(O::CLAIMED));
    let r = f.touch(Move, 16, 50.0, 360.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.slider)]);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    let r = f.touch(Up, 32, 52.0, 422.0);
    assert!(r.outcome.contains(O::CLAIMED));
    assert!(f.kinds().contains(&(Some(Lost), f.slider)));
}

#[test]
fn long_press_requests_a_context_menu_on_the_frame_clock() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 250.0);
    // Hosts and the runtime tick on their own clock: the countdown starts on the next frame.
    assert_eq!(f.scene.gesture_demand(5_000), TickDemand::NextFrame);
    assert!(f.tick(5_000).outcome.is_empty());
    assert_eq!(f.scene.gesture_demand(5_100), TickDemand::AfterMs(400));
    assert!(f.tick(5_499).outcome.is_empty() && f.kinds().is_empty());
    let r = f.tick(5_500);
    assert!(r.outcome.contains(O::CONSUMED) && r.changed);
    assert_eq!(f.kinds(), [(Some(Cancel), f.menu), (Some(Lost), f.menu), (Some(Leave), f.menu), (Some(ContextMenu), f.menu)]);
    assert!(!f.active(f.menu));
    assert_eq!(f.scene.gesture_demand(5_500), TickDemand::Idle);
    // The rest of the contact is the core's: no move scrolls, no Press.
    let r = f.touch(Move, 700, 50.0, 150.0);
    assert!(r.outcome.contains(O::CONSUMED) && f.kinds().is_empty());
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 720, 50.0, 150.0);
    assert!(f.kinds().is_empty());
}

#[test]
fn slop_or_release_before_the_deadline_cancel_the_long_press() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 250.0);
    f.tick(1_000);
    f.touch(Move, 100, 50.0, 230.0);
    assert!(f.kinds().contains(&(Some(Cancel), f.menu)), "the list took the drag over");
    assert_eq!(f.scene.gesture_demand(1_100), TickDemand::Idle);
    f.tick(2_000);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(ContextMenu)));
    f.touch(Up, 120, 50.0, 230.0);

    f.touch(Down, 3_000, 50.0, 250.0);
    f.tick(3_000);
    f.touch(Up, 3_100, 50.0, 250.0);
    assert!(f.kinds().contains(&(Some(Press), f.menu)) || !f.kinds().iter().any(|k| k.0 == Some(ContextMenu)));
    f.tick(4_000);
    assert!(f.kinds().is_empty());
}

#[test]
fn the_mouse_keeps_w3c_click_rules_and_never_drag_scrolls() {
    let mut f = Fx::new();
    f.send(Down, NV_POINTER_TYPE_MOUSE, 1, 0, 50.0, 80.0);
    let r = f.send(Move, NV_POINTER_TYPE_MOUSE, 1, 16, 50.0, 20.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.send(Up, NV_POINTER_TYPE_MOUSE, 1, 32, 50.0, 20.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "{:?}", f.kinds());
}

#[test]
fn pen_drags_scroll_like_touch() {
    let mut f = Fx::new();
    f.send(Down, NV_POINTER_TYPE_PEN, 9, 0, 50.0, 80.0);
    let r = f.send(Move, NV_POINTER_TYPE_PEN, 9, 16, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    f.send(Up, NV_POINTER_TYPE_PEN, 9, 32, 50.0, 40.0);
}

#[test]
fn a_second_finger_during_a_scroll_stays_a_secondary_app_pointer() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    f.touch(Move, 16, 50.0, 60.0);
    let r = f.send(Down, NV_POINTER_TYPE_TOUCH, 4, 20, 450.0, 50.0);
    assert!(r.outcome.contains(O::TARGETED) && !r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Down), f.outside)));
    assert!(!f.active(f.outside), "secondary contacts never take :active");
    f.touch(Move, 32, 50.0, 40.0);
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    f.send(Up, NV_POINTER_TYPE_TOUCH, 4, 40, 450.0, 50.0);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(Press)), "secondary contacts never click");
    f.touch(Up, 48, 50.0, 40.0);
    // Both ended: the next contact is primary again and taps.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 5, 100, 450.0, 50.0);
    f.send(Up, NV_POINTER_TYPE_TOUCH, 5, 110, 450.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.outside)));
}

#[test]
fn cancel_ends_a_scroll_silently_and_a_pending_arena_with_pointercancel() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    f.touch(Move, 16, 50.0, 60.0);
    let r = f.touch(Cancel, 32, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED) && f.kinds().is_empty());
    f.touch(Down, 100, 50.0, 250.0);
    f.tick(100);
    let r = f.touch(Cancel, 120, 50.0, 250.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Cancel), f.menu)));
    assert_eq!(f.scene.gesture_demand(200), TickDemand::Idle);
    // Cancel-all (window blur) mid-scroll drops every arena.
    f.touch(Down, 300, 50.0, 80.0);
    f.touch(Move, 316, 50.0, 40.0);
    f.send(Cancel, NV_POINTER_TYPE_TOUCH, NV_POINTER_ID_ALL, 320, 0.0, 0.0);
    f.touch(Down, 400, 50.0, 50.0);
    f.touch(Up, 410, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn a_new_down_replaces_a_taken_over_contact_whose_end_was_lost() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    assert!(f.touch(Move, 16, 50.0, 40.0).outcome.contains(O::CONSUMED));
    // The host never delivered the up: the same contact id goes down again.
    let r = f.touch(Down, 500, 50.0, 30.0);
    assert!(!r.outcome.contains(O::CONSUMED) && r.outcome.contains(O::TARGETED), "{r:?}");
    assert!(f.kinds().contains(&(Some(Down), f.button)));
    f.touch(Up, 510, 50.0, 30.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn gesture_settings_drive_the_slop_and_the_long_press() {
    let mut f = Fx::new();
    f.scene.set_gesture_settings(NvGestureSettings { touch_slop_dp: 30.0, long_press_ms: nativeview_abi::DurationMs(200), ..NvGestureSettings::default() });
    f.touch(Down, 0, 50.0, 250.0);
    let r = f.touch(Move, 16, 50.0, 225.0);
    assert!(!r.outcome.contains(O::CONSUMED), "25 px is inside a 30 px slop");
    f.tick(1_000);
    assert_eq!(f.scene.gesture_demand(1_000), TickDemand::AfterMs(200));
    f.tick(1_200);
    assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)));
    f.touch(Up, 1_300, 50.0, 225.0);
}

#[test]
fn warm_gesture_cycles_do_not_allocate() {
    let mut f = Fx::new();
    let cycle = |f: &mut Fx, t: u64| {
        f.touch(Down, t, 50.0, 80.0);
        f.touch(Up, t + 10, 50.0, 80.0);
        f.touch(Down, t + 20, 50.0, 280.0);
        f.touch(Move, t + 30, 50.0, 250.0);
        f.touch(Move, t + 40, 50.0, 230.0);
        f.touch(Up, t + 50, 50.0, 230.0);
        f.touch(Down, t + 60, 50.0, 250.0);
        f.tick(t + 60);
        f.tick(t + 600);
        f.touch(Up, t + 700, 50.0, 250.0);
        // Scroll back so every cycle drags the same way.
        f.scene.set_scroll_offset_raw(f.list, 0.0, 0.0);
    };
    for i in 0..3 {
        cycle(&mut f, i * 1_000);
    }
    let ((), allocs) = count_allocs(|| {
        for i in 3..11 {
            cycle(&mut f, i * 1_000);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm tap / scroll / long-press cycles allocate");
}

#[test]
fn scroll_drag_and_touch_action_use_deepest_painted_under_ancestor_listener() {
    let mut f = Fx::new();
    // Attach an interaction listener to ROOT (above `list`) and place two non-interactive
    // children inside `list`: one normal, one with `touch-action: none`.
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    tx.edit::<Interaction>(NodeId::ROOT).listeners(listeners());
    let plain = boxed(&mut tx, 0.0, 460.0, 150.0, 100.0);
    let blocked = boxed(&mut tx, 150.0, 460.0, 150.0, 100.0);
    let filler = boxed(&mut tx, 0.0, 900.0, 300.0, 100.0);
    tx.edit::<Interaction>(blocked).touch_action(TouchAction::NONE);
    tx.set_children(f.list, &[f.button, f.carousel, f.menu, f.panx, f.slider, plain, blocked, filler]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);

    // Dragging on `plain` must still find `list` even though `p.hit` resolves to `ROOT`.
    f.touch(Down, 0, 50.0, 510.0);
    let r = f.touch(Move, 16, 50.0, 480.0);
    assert!(r.outcome.contains(O::CONSUMED), "scroll container below ancestor listener must consume drag");
    assert!(f.offset(f.list).1 > 0.0, "list must scroll when dragging a non-interactive child");
    f.touch(Up, 32, 50.0, 480.0);

    // Dragging on `blocked` (`touch-action: none`, no listener) must still honor `touch-action`.
    let before = f.offset(f.list).1;
    f.touch(Down, 100, 200.0, 510.0);
    let r = f.touch(Move, 116, 200.0, 480.0);
    assert!(!r.outcome.contains(O::CONSUMED), "touch-action: none on non-interactive child must block scroll");
    assert_eq!(f.offset(f.list).1, before);
    f.touch(Up, 132, 200.0, 480.0);
}

#[test]
fn tick_fired_long_press_uses_event_clock_timestamp() {
    let mut f = Fx::new();
    // Pointer down at event clock t = 200 ms; frame clock is at 50_000 ms.
    f.touch(Down, 200, 50.0, 250.0);
    f.tick(50_000);
    let r = f.tick(50_500);
    assert!(r.outcome.contains(O::CONSUMED));
    let ctx = f
        .out
        .as_validated()
        .iter()
        .find(|e| e.interaction() == Some(ContextMenu))
        .expect("ContextMenu emitted");
    assert_eq!(ctx.timestamp(), TimestampUs(700_000), "must use pointer event clock (200ms + 500ms)");
}

#[test]
fn lifting_scrolling_finger_hands_off_to_second_finger_on_same_scroller() {
    let mut f = Fx::new();
    // Finger 1 starts scrolling `list`.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50.0, 80.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 10, 16, 50.0, 60.0);
    let after_first = f.offset(f.list).1;
    assert_eq!(after_first, 12.0);
    // Finger 2 lands inside `list` (on `f.button`, viewport y = 50 -> content y = 62).
    f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 24, 50.0, 50.0);
    // Finger 1 lifts: scroll hands off to Finger 2 (no jump, Finger 2 cancelled from app).
    let r = f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 32, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Cancel), f.button)), "Finger 2 handed off: {:?}", f.kinds());
    assert_eq!(f.offset(f.list).1, after_first, "handoff must not jump");
    // Moving Finger 2 continues scrolling `list`.
    let r = f.send(Move, NV_POINTER_TYPE_TOUCH, 11, 48, 50.0, 20.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list).1, after_first + 30.0);
    // Lifting Finger 2 ends the scroll gesture cleanly.
    let r = f.send(Up, NV_POINTER_TYPE_TOUCH, 11, 64, 50.0, 20.0);
    assert!(r.outcome.contains(O::CONSUMED));
}

#[test]
fn bounce_container_without_overflow_does_not_claim_scroll_drag() {
    let mut f = Fx::new();
    // Add a non-overflowing vertical scroll container with bounce=true outside `list`.
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let short_scroller = boxed(&mut tx, 520.0, 0.0, 200.0, 200.0);
    tx.edit::<Scroll>(short_scroller).axes(ScrollAxes::Vertical).bounce(true);
    let child = boxed(&mut tx, 0.0, 0.0, 200.0, 50.0);
    tx.edit::<Interaction>(child).listeners(listeners());
    tx.set_children(short_scroller, &[child]);
    tx.set_children(NodeId::ROOT, &[f.list, f.outside, short_scroller]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);

    assert!(
        !f.scene.scroll_chain_can_consume(&f.store, child, 0.0, 20.0),
        "non-overflowing bounce container must not report consumable"
    );
    f.touch(Down, 0, 550.0, 25.0);
    let r = f.touch(Move, 16, 550.0, 5.0);
    assert!(!r.outcome.contains(O::CONSUMED), "non-overflowing bounce container must not take over drag");
    f.touch(Up, 32, 550.0, 5.0);
}

#[test]
fn scroll_handoff_never_steals_captured_or_taken_over_second_finger() {
    let mut f = Fx::new();
    // Finger 1 starts scrolling `list`.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50.0, 80.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 10, 16, 50.0, 60.0);
    let after_first = f.offset(f.list).1;
    assert_eq!(after_first, 12.0);
    // Finger 2 lands on `slider` (y = 400..450 -> viewport y = 400 after scroll 12), which claims capture!
    let r_slider = f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 24, 50.0, 405.0);
    assert!(r_slider.outcome.contains(O::CLAIMED), "slider must claim Finger 2: {:?}", r_slider.outcome);
    // Finger 1 lifts: scroll must NOT hand off to Finger 2 (slider keeps capture, no PointerCancel on slider).
    let _ = f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 32, 50.0, 60.0);
    assert!(
        !f.kinds().iter().any(|&(k, _)| k == Some(Cancel)),
        "captured slider finger must not be cancelled/stolen by scroll handoff: {:?}",
        f.kinds()
    );
    // Moving Finger 2 continues driving `slider`, NOT scrolling `list`.
    let r_move = f.send(Move, NV_POINTER_TYPE_TOUCH, 11, 48, 80.0, 360.0);
    assert!(!r_move.outcome.contains(O::CONSUMED));
    assert!(r_move.outcome.contains(O::CLAIMED));
    assert_eq!(f.offset(f.list).1, after_first, "list must not scroll while slider owns Finger 2");
    assert!(f.kinds().contains(&(Some(Move), f.slider)), "slider must keep receiving Finger 2 moves: {:?}", f.kinds());
    let _ = f.send(Up, NV_POINTER_TYPE_TOUCH, 11, 64, 80.0, 360.0);
}
