//! Core pointer resolution (`LaidOutScene::resolve_pointer`): mouse hover / press, touch implicit
//! capture, secondary pointers, declarative and app-requested W3C capture, table overflow, the
//! top-layer press (light dismiss, modal barrier), cancel-all, invalid capture targets, and a
//! positive-controlled zero-allocation steady state.

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, SurfaceId, TimestampUs,
    ValidatedEvent, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType, MAX_ACTIVE_POINTERS};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerOutcomeFlags as O, PointerResolution, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::{
    Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, PointerCaptureMode, Position,
    core_realization_order,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{
    GotPointerCapture as Got, LostPointerCapture as Lost, PointerCancel as Cancel,
    PointerDown as Down, PointerEnter as Enter, PointerLeave as Leave, PointerMove as Move,
    PointerUp as Up, Press,
};

pub(crate) const S: SurfaceId = SurfaceId::new(1, 0);

pub(crate) struct Fx {
    pub(crate) store: NodeStore,
    pub(crate) scene: LaidOutScene<TaffyStoreLayout>,
    /// `(0, 0) .. (100, 50)`.
    pub(crate) a: NodeId,
    /// `(200, 0) .. (300, 50)`.
    pub(crate) b: NodeId,
    /// `capture_on_primary_down` owner `(0, 100) .. (200, 150)` holding `thumb` `(0, 100) .. (20, 150)`.
    pub(crate) slider: NodeId,
    pub(crate) thumb: NodeId,
    /// Optional overlay `(400, 0) .. (500, 100)` holding `ov_btn`.
    pub(crate) overlay: NodeId,
    pub(crate) ov_btn: NodeId,
    pub(crate) out: EventBatchBuf,
    pub(crate) raw: EventBatchBuf,
}

fn all_pointer_events() -> EventSet<InteractionEvent> {
    [Down, Move, Up, Enter, Leave, Cancel, Got, Lost, Press]
        .into_iter()
        .fold(EventSet::default(), EventSet::with)
}

fn boxed(tx: &mut nativeview_store::Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    tx.edit::<Interaction>(id).listeners(all_pointer_events());
    id
}

impl Fx {
    /// `overlay`: `None` (closed), `Some(layer, flags)` opens it.
    pub(crate) fn new(open: Option<(OverlayLayer, OverlayFlags)>) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let ids = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(800.0)).height(Length::points(600.0));
            let a = boxed(&mut tx, 0.0, 0.0, 100.0, 50.0);
            let b = boxed(&mut tx, 200.0, 0.0, 100.0, 50.0);
            let slider = boxed(&mut tx, 0.0, 100.0, 200.0, 50.0);
            tx.edit::<Interaction>(slider).capture_mode(PointerCaptureMode::OnPrimaryDown);
            let thumb = boxed(&mut tx, 0.0, 0.0, 20.0, 50.0);
            tx.set_children(slider, &[thumb]);
            let overlay = boxed(&mut tx, 400.0, 0.0, 100.0, 100.0);
            let (layer, flags) = open.unwrap_or((OverlayLayer::Popover, OverlayFlags::NONE));
            tx.edit::<Overlay>(overlay).layer(layer).options(flags);
            let ov_btn = boxed(&mut tx, 0.0, 0.0, 50.0, 50.0);
            tx.set_children(overlay, &[ov_btn]);
            tx.set_children(NodeId::ROOT, &[a, b, slider, overlay]);
            tx.commit_into(&mut changes);
            (a, b, slider, thumb, overlay, ov_btn)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        let (a, b, slider, thumb, overlay, ov_btn) = ids;
        Self {
            store,
            scene,
            a,
            b,
            slider,
            thumb,
            overlay,
            ov_btn,
            out: EventBatchBuf::with_capacity(16, 64),
            raw: EventBatchBuf::with_capacity(1, 0),
        }
    }

    pub(crate) fn send(&mut self, kind: InteractionEvent, ty: u8, id: u32, button: u8, x: f32, y: f32) -> PointerResolution {
        self.raw.clear();
        self.out.clear();
        let flags = EventFlags::EMPTY.with_pointer_button(button);
        self.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(7), event: kind, x, y, pointer_id: id, buttons: 0, pointer_type: ty, flags });
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        self.scene.resolve_pointer(&self.store, &ev, &mut self.out).expect("raw pointer sample")
    }

    pub(crate) fn mouse(&mut self, kind: InteractionEvent, x: f32, y: f32) -> PointerResolution {
        self.send(kind, NV_POINTER_TYPE_MOUSE, 1, 0, x, y)
    }

    pub(crate) fn touch(&mut self, kind: InteractionEvent, id: u32, x: f32, y: f32) -> PointerResolution {
        self.send(kind, NV_POINTER_TYPE_TOUCH, id, 0, x, y)
    }

    /// `(kind, target, pointer_id, isPrimary, CAPTURE, NO_BUBBLE)` of every resolved event.
    fn events(&self) -> Vec<(Option<InteractionEvent>, NodeId, u32, bool, bool, bool)> {
        self.out.as_validated().iter().map(row).collect()
    }

    pub(crate) fn kinds(&self) -> Vec<(Option<InteractionEvent>, NodeId)> {
        self.out.as_validated().iter().map(|e| (e.interaction(), e.node())).collect()
    }

    pub(crate) fn state(&self, id: NodeId) -> InteractionState {
        self.scene.interaction_state(id)
    }
}

fn row(e: ValidatedEvent<'_>) -> (Option<InteractionEvent>, NodeId, u32, bool, bool, bool) {
    let f = e.flags();
    (e.interaction(), e.node(), e.pointer_id(), e.is_primary(), f.contains(EventFlags::CAPTURE), f.contains(EventFlags::NO_BUBBLE))
}

#[test]
fn mouse_hover_press_and_release_synthesize_w3c_stream_and_pseudo_states() {
    let mut f = Fx::new(None);
    let r = f.mouse(Move, 10.0, 10.0);
    assert!(r.changed && r.outcome == O::TARGETED);
    assert_eq!(f.kinds(), vec![(Some(Enter), f.a), (Some(Move), f.a)], "ROOT does not listen");
    assert!(f.events().iter().all(|e| e.2 == 1 && e.3), "mouse events are primary with id 1");
    assert_eq!(f.state(f.a), InteractionState::HOVER);

    let r = f.mouse(Down, 10.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED, "mouse never captures implicitly");
    assert_eq!(f.kinds(), vec![(Some(Down), f.a)]);
    assert_eq!(f.state(f.a), InteractionState::HOVER | InteractionState::ACTIVE);

    let r = f.mouse(Move, 210.0, 10.0);
    assert_eq!(f.kinds(), vec![(Some(Leave), f.a), (Some(Enter), f.b), (Some(Move), f.b)]);
    assert!(f.events()[..2].iter().all(|e| e.5), "enter / leave never bubble");
    assert!(r.changed);
    assert_eq!(f.state(f.a), InteractionState::NONE, "drag-off cancels :active");

    let r = f.mouse(Up, 210.0, 10.0);
    // W3C: the click of a drag-off goes to the common ancestor of press and release.
    assert_eq!(r.clicked, Some(NodeId::ROOT));
    assert_eq!(f.kinds(), vec![(Some(Up), f.b), (Some(Press), NodeId::ROOT)]);

    let _ = f.mouse(Down, 210.0, 10.0);
    let r = f.mouse(Up, 220.0, 20.0);
    assert_eq!(r.clicked, Some(f.b));
    assert_eq!(f.kinds(), vec![(Some(Up), f.b), (Some(Press), f.b)]);

    let r = f.mouse(Leave, 900.0, 10.0);
    assert!(r.changed);
    assert_eq!(f.kinds(), vec![(Some(Leave), f.b)]);
    assert_eq!(f.state(f.b), InteractionState::NONE);
}

#[test]
fn secondary_mouse_button_neither_activates_nor_presses() {
    let mut f = Fx::new(None);
    let r = f.send(Down, NV_POINTER_TYPE_MOUSE, 1, 2, 10.0, 10.0);
    assert_eq!((r.outcome, f.kinds()), (O::TARGETED, vec![(Some(Down), f.a)]));
    let slot = *f.scene.interaction_tracker().pointers().get(PointerKey::MOUSE).expect("a held button activates the pointer");
    assert_eq!(slot.buttons, 1 << 2);
    assert_eq!(f.state(f.a), InteractionState::NONE);
    assert_eq!(f.scene.interaction_tracker().active_key(), None);
    let r = f.send(Up, NV_POINTER_TYPE_MOUSE, 1, 2, 10.0, 10.0);
    assert_eq!((r.clicked, f.kinds()), (None, vec![(Some(Up), f.a)]));
    assert!(f.scene.interaction_tracker().pointers().is_empty(), "releasing the last held button ends it");
}

#[test]
fn a_right_drag_can_capture_and_chords_keep_the_pointer() {
    let mut f = Fx::new(None);
    let mouse = PointerKey::MOUSE;
    let _ = f.send(Down, NV_POINTER_TYPE_MOUSE, 1, 2, 10.0, 10.0);
    f.scene.request_pointer_capture(&f.store, PointerCaptureRequest { key: mouse, node: f.a, capture: true }).expect("an active right-drag captures");
    let r = f.mouse(Move, 210.0, 10.0);
    assert_eq!(r.capture, Some(f.a));
    assert_eq!(f.kinds(), vec![(Some(Got), f.a), (Some(Move), f.a)]);
    // A chorded middle button joins the pointer; its release leaves the right button held.
    let _ = f.send(Down, NV_POINTER_TYPE_MOUSE, 1, 1, 210.0, 10.0);
    assert_eq!(f.events(), vec![(Some(Down), f.a, 1, true, true, true)]);
    let _ = f.send(Up, NV_POINTER_TYPE_MOUSE, 1, 1, 210.0, 10.0);
    assert_eq!(f.kinds(), vec![(Some(Up), f.a)]);
    assert_eq!(f.scene.interaction_tracker().pointers().capture_of(mouse), Some(f.a));
    let _ = f.send(Up, NV_POINTER_TYPE_MOUSE, 1, 2, 210.0, 10.0);
    assert_eq!(f.kinds(), vec![(Some(Up), f.a), (Some(Lost), f.a)]);
    assert!(f.scene.interaction_tracker().pointers().is_empty());
}

#[test]
fn a_press_on_a_held_button_cancels_the_stale_press_first() {
    let mut f = Fx::new(None);
    let _ = f.mouse(Down, 10.0, 10.0);
    // The release was lost: the next press cancels the stale one (no `Press` for it).
    let r = f.mouse(Down, 210.0, 10.0);
    assert_eq!(r.clicked, None);
    assert_eq!(f.kinds(), vec![(Some(Cancel), f.a), (Some(Leave), f.a), (Some(Enter), f.b), (Some(Down), f.b)]);
    let slot = *f.scene.interaction_tracker().pointers().get(PointerKey::MOUSE).expect("pressed");
    assert_eq!((slot.down_target, slot.down_xy), (f.b, [210.0, 10.0]));
    assert_eq!((f.state(f.a), f.state(f.b)), (InteractionState::NONE, InteractionState::HOVER | InteractionState::ACTIVE));
    let r = f.mouse(Up, 210.0, 10.0);
    assert_eq!(r.clicked, Some(f.b));

    let _ = f.touch(Down, 7, 10.0, 10.0);
    let _ = f.touch(Down, 7, 210.0, 10.0);
    assert_eq!(
        f.events(),
        vec![
            (Some(Cancel), f.a, 7, true, true, true),
            (Some(Lost), f.a, 7, true, false, false),
            (Some(Leave), f.a, 7, true, false, true),
            (Some(Enter), f.b, 7, true, false, true),
            (Some(Down), f.b, 7, true, true, false),
            (Some(Got), f.b, 7, true, false, false),
        ]
    );
}

#[test]
fn a_mouse_press_never_steals_the_touch_press() {
    let mut f = Fx::new(None);
    let _ = f.touch(Down, 1, 10.0, 10.0);
    let _ = f.mouse(Down, 210.0, 10.0);
    assert_eq!(f.state(f.a), InteractionState::ACTIVE, "the touch keeps :active");
    assert_eq!(f.state(f.b), InteractionState::HOVER, "the mouse still hovers");
    let r = f.mouse(Up, 210.0, 10.0);
    assert_eq!(r.clicked, None, "the mouse never owned the press");
    let r = f.touch(Up, 1, 10.0, 10.0);
    assert_eq!(r.clicked, Some(f.a), "the touch release still presses");
}

#[test]
fn touch_captures_implicitly_has_no_sticky_hover_and_releases_per_pointer() {
    let mut f = Fx::new(None);
    let r = f.touch(Down, 5, 10.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED | O::CAPTURED, "implicit capture is no claim");
    assert_eq!(r.capture, Some(f.a));
    assert_eq!(f.kinds(), vec![(Some(Enter), f.a), (Some(Down), f.a), (Some(Got), f.a)], "touch enters its down chain");
    assert!(f.events()[1].4, "the captured down carries CAPTURE");
    assert_eq!(f.state(f.a), InteractionState::ACTIVE, "touch sets :active, never :hover");

    // Within the touch slop (the core arena would otherwise cancel the tap).
    let r = f.touch(Move, 5, 14.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED | O::CAPTURED);
    assert_eq!(f.events(), vec![(Some(Move), f.a, 5, true, true, true)]);
    assert!(!r.changed, "captured moves freeze pseudo-state");

    // A second finger is secondary: its own capture, no :active, no Press.
    let _ = f.touch(Down, 6, 210.0, 10.0);
    assert_eq!(
        f.events(),
        vec![
            (Some(Enter), f.b, 6, false, false, true),
            (Some(Down), f.b, 6, false, true, false),
            (Some(Got), f.b, 6, false, false, false)
        ]
    );
    assert_eq!(f.state(f.b), InteractionState::NONE);
    let r = f.touch(Up, 6, 210.0, 10.0);
    assert_eq!(r.clicked, None);
    assert_eq!(f.kinds(), vec![(Some(Up), f.b), (Some(Lost), f.b), (Some(Leave), f.b)]);
    assert_eq!(f.scene.interaction_tracker().pointers().capture_of(PointerKey::new(PointerType::Touch, 5)), Some(f.a));

    let r = f.touch(Up, 5, 10.0, 10.0);
    assert_eq!(r.clicked, Some(f.a));
    assert_eq!(
        f.kinds(),
        vec![(Some(Up), f.a), (Some(Lost), f.a), (Some(Leave), f.a), (Some(Press), f.a)],
        "touch leaves its down chain after lostpointercapture, before the click"
    );
    assert!(f.scene.interaction_tracker().pointers().is_empty());
}

#[test]
fn declarative_capture_claims_and_routes_to_the_owner() {
    let mut f = Fx::new(None);
    let r = f.mouse(Down, 5.0, 110.0);
    assert_eq!(r.outcome, O::TARGETED | O::CAPTURED | O::CLAIMED);
    assert_eq!(r.capture, Some(f.slider));
    let ev = f.events();
    assert_eq!(ev.iter().map(|e| (e.0, e.1)).filter(|e| e.0 == Some(Down) || e.0 == Some(Got)).collect::<Vec<_>>(), vec![(Some(Down), f.thumb), (Some(Got), f.slider)]);
    let r = f.mouse(Move, 600.0, 400.0);
    assert_eq!(r.outcome, O::TARGETED | O::CAPTURED | O::CLAIMED);
    assert_eq!(f.events(), vec![(Some(Move), f.slider, 1, true, true, true)]);
    assert_eq!(f.scene.interaction_tracker().captured_node(), Some(f.slider), "capture governs the cursor");
    let _ = f.mouse(Up, 600.0, 400.0);
    assert_eq!(
        f.kinds(),
        vec![(Some(Up), f.slider), (Some(Lost), f.slider), (Some(Leave), f.thumb), (Some(Leave), f.slider)],
        "boundary events of the released capture follow lostpointercapture"
    );
}

#[test]
fn app_capture_requests_are_pending_until_the_next_sample() {
    let mut f = Fx::new(None);
    let mouse = PointerKey::MOUSE;
    let req = |node, capture| PointerCaptureRequest { key: mouse, node, capture };
    assert!(f.scene.request_pointer_capture(&f.store, req(f.b, true)).is_err(), "inactive pointer");
    let _ = f.mouse(Down, 10.0, 10.0);
    f.scene.request_pointer_capture(&f.store, req(f.b, true)).unwrap();
    assert!(f.scene.interaction_tracker().pointers().has_capture(mouse, f.b));
    let r = f.mouse(Move, 10.0, 300.0);
    assert_eq!(r.outcome, O::TARGETED | O::CAPTURED | O::CLAIMED, "an app request claims");
    assert_eq!(f.kinds(), vec![(Some(Got), f.b), (Some(Move), f.b)]);
    f.scene.request_pointer_capture(&f.store, req(f.b, false)).unwrap();
    let _ = f.mouse(Move, 10.0, 10.0);
    assert_eq!(f.kinds(), vec![(Some(Lost), f.b), (Some(Move), f.a)]);
    // A disabled target is refused.
    let mut changes = ChangeSet::default();
    {
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.b).disabled(true);
        tx.commit_into(&mut changes);
    }
    f.scene.commit_frame(&f.store, &changes);
    assert!(f.scene.request_pointer_capture(&f.store, req(f.b, true)).is_err());
}

#[test]
fn capture_target_removed_mid_drag_falls_back_to_hit_testing() {
    let mut f = Fx::new(None);
    let _ = f.touch(Down, 1, 210.0, 10.0);
    let mut changes = ChangeSet::default();
    {
        let mut tx = f.store.tx();
        tx.set_children(NodeId::ROOT, &[f.a, f.slider, f.overlay]);
        tx.commit_into(&mut changes);
    }
    f.scene.commit_frame(&f.store, &changes);
    let r = f.touch(Move, 1, 10.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED);
    assert_eq!(f.kinds(), vec![(Some(Move), f.a)], "the removed target's loss goes to the (silent) root");
}

#[test]
fn a_capture_target_disabled_mid_drag_gets_its_lost_pointer_capture() {
    let mut f = Fx::new(None);
    let _ = f.mouse(Down, 5.0, 110.0);
    let mut changes = ChangeSet::default();
    {
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.slider).disabled(true);
        tx.commit_into(&mut changes);
    }
    f.scene.commit_frame(&f.store, &changes);
    let r = f.mouse(Move, 10.0, 10.0);
    assert!(!r.outcome.contains(O::CAPTURED));
    assert_eq!(f.kinds().first(), Some(&(Some(Lost), f.slider)), "W3C: the pruned capture target loses it before the next event");
    assert_eq!(f.kinds().last(), Some(&(Some(Move), f.a)));
    let _ = f.mouse(Move, 12.0, 10.0);
    assert!(!f.kinds().contains(&(Some(Lost), f.slider)), "lost once");
}

#[test]
fn eleventh_contact_is_refused_with_a_cancel() {
    let mut f = Fx::new(None);
    for id in 0..MAX_ACTIVE_POINTERS as u32 {
        assert!(!f.touch(Down, id, 10.0, 10.0).outcome.contains(O::REFUSED));
    }
    let r = f.touch(Down, 99, 210.0, 10.0);
    assert_eq!(r.outcome, O::REFUSED);
    assert_eq!(f.events(), vec![(Some(Cancel), f.b, 99, false, false, false)]);
    assert!(f.scene.interaction_tracker().pointers().get(PointerKey::new(PointerType::Touch, 99)).is_none());
    // W3C: nothing follows the refused contact's `pointercancel` until it ends.
    for (kind, x) in [(Move, 220.0), (Move, 10.0), (Up, 10.0)] {
        let r = f.touch(kind, 99, x, 10.0);
        assert_eq!((r.outcome, f.out.len()), (O::REFUSED, 0), "{kind:?}");
    }
    // Ended: a later contact with the same id is a new pointer again.
    let _ = f.touch(Up, 0, 10.0, 10.0);
    let r = f.touch(Down, 99, 210.0, 10.0);
    assert_eq!(r.capture, Some(f.b));
    // A refused mouse is dropped until its release too, then hovers again.
    let r = f.mouse(Down, 10.0, 10.0);
    assert_eq!(r.outcome, O::REFUSED);
    assert_eq!(f.mouse(Move, 210.0, 10.0).outcome, O::REFUSED);
    assert_eq!(f.mouse(Up, 210.0, 10.0).outcome, O::REFUSED);
    let r = f.mouse(Move, 212.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED);
}

#[test]
fn orphan_touch_samples_after_a_cancel_all_deliver_nothing() {
    let mut f = Fx::new(None);
    let _ = f.touch(Down, 1, 10.0, 10.0);
    let _ = f.send(Cancel, NV_POINTER_TYPE_MOUSE, NV_POINTER_ID_ALL, 0, 0.0, 0.0);
    for kind in [Move, Up] {
        let r = f.touch(kind, 1, 210.0, 10.0);
        assert_eq!((r, f.out.len()), (PointerResolution::default(), 0), "{kind:?}");
    }
}

#[test]
fn refusal_overflow_and_resolution_allocate_nothing() {
    assert_counts_only_this_thread();
    let mut f = Fx::new(None);
    let run = |f: &mut Fx| {
        for id in 0..=MAX_ACTIVE_POINTERS as u32 {
            let _ = f.touch(Down, id, 10.0 + id as f32, 10.0);
        }
        for id in 0..=MAX_ACTIVE_POINTERS as u32 {
            let _ = f.touch(Move, id, 210.0, 10.0);
        }
        for id in 0..=MAX_ACTIVE_POINTERS as u32 {
            let _ = f.touch(Up, id, 210.0, 10.0);
        }
    };
    run(&mut f);
    run(&mut f);
    let (probe, n) = count_allocs(|| Box::new(1u8));
    assert!(n >= 1);
    drop(probe);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..50 {
            run(&mut f);
        }
    });
    assert_eq!(allocs, 0, "overflow / refusal allocated {allocs} times");
    assert!(f.scene.interaction_tracker().pointers().is_empty());
    assert!(!f.scene.interaction_tracker().pointers().is_refused(PointerKey::new(PointerType::Touch, MAX_ACTIVE_POINTERS as u32)));
}

#[test]
fn only_a_resolved_move_keeps_its_coalesced_samples() {
    use nativeview_abi::{NvPointerExt, NvPointerSample};
    let mut f = Fx::new(None);
    let ext = NvPointerExt { pressure: 0.5, ..NvPointerExt::default() };
    let samples = [NvPointerSample { timestamp: TimestampUs(3), x: 1.0, y: 2.0, pressure: 0.25, _pad: 0 }; 2];
    let send = |f: &mut Fx, kind, x| {
        f.raw.clear();
        f.out.clear();
        f.raw.try_push_pointer_raw_ext(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(7), event: kind, x, y: 10.0, pointer_id: 4, buttons: 0, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::EMPTY }, Some(ext), &samples)
            .expect("pen sample");
        let ev = f.raw.as_validated().get(0).expect("one sample");
        let _ = f.scene.resolve_pointer(&f.store, &ev, &mut f.out);
    };
    send(&mut f, Move, 10.0);
    let evs: Vec<_> = f.out.as_validated().iter().map(|e| (e.interaction(), e.pointer_ext().map(|x| (x.pressure, x.coalesced_count)), e.coalesced_sample(1))).collect();
    assert_eq!(evs, vec![(Some(Enter), Some((0.5, 0)), None), (Some(Move), Some((0.5, 2)), Some(samples[1]))]);
    send(&mut f, Down, 10.0);
    assert!(f.out.as_validated().iter().all(|e| e.pointer_ext().is_some_and(|x| x.coalesced_count == 0 && x.pressure == 0.5)));
}

#[test]
fn cancel_all_cancels_every_pointer_with_its_own_id() {
    let mut f = Fx::new(None);
    let _ = f.mouse(Move, 10.0, 10.0);
    let _ = f.touch(Down, 3, 10.0, 10.0);
    let _ = f.send(Down, NV_POINTER_TYPE_PEN, 9, 0, 210.0, 10.0);
    let r = f.send(Cancel, NV_POINTER_TYPE_MOUSE, NV_POINTER_ID_ALL, 0, 0.0, 0.0);
    assert!(r.changed);
    let ev = f.events();
    assert!(ev.contains(&(Some(Cancel), f.a, 3, true, true, true)));
    assert!(ev.contains(&(Some(Lost), f.a, 3, true, false, false)));
    assert!(ev.contains(&(Some(Cancel), f.b, 9, true, true, true)));
    assert!(ev.contains(&(Some(Lost), f.b, 9, true, false, false)));
    assert!(f.scene.interaction_tracker().pointers().is_empty());
    assert_eq!((f.state(f.a), f.state(f.b)), (InteractionState::NONE, InteractionState::NONE));
}

#[test]
fn press_outside_light_dismiss_popover_closes_it_first() {
    let mut f = Fx::new(Some((OverlayLayer::Popover, OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS)));
    let _ = f.mouse(Down, 410.0, 10.0);
    assert!(f.kinds().iter().all(|k| k.0.is_some()), "a press inside closes nothing");
    let _ = f.mouse(Up, 410.0, 10.0);
    let r = f.mouse(Down, 10.0, 10.0);
    assert_eq!(r.outcome, O::TARGETED);
    let ev: Vec<_> = f.out.as_validated().iter().map(|e| (e.is_custom(), e.node())).collect();
    assert_eq!(ev.first(), Some(&(true, f.overlay)), "close precedes the press");
    assert_eq!(f.kinds().last(), Some(&(Some(Down), f.a)), "the dismissing press still lands");
}

#[test]
fn press_outside_modal_is_swallowed_until_it_ends() {
    let mut f = Fx::new(Some((OverlayLayer::Modal, OverlayFlags::OPEN)));
    let r = f.touch(Down, 1, 10.0, 10.0);
    assert_eq!((r.outcome, f.out.len()), (O::MODAL_BARRIER, 0));
    let r = f.touch(Move, 1, 410.0, 10.0);
    assert_eq!((r.outcome, f.out.len()), (O::MODAL_BARRIER, 0));
    let r = f.touch(Up, 1, 410.0, 10.0);
    assert_eq!((r.outcome, f.out.len()), (O::MODAL_BARRIER, 0));
    assert!(f.scene.interaction_tracker().pointers().is_empty());
    let r = f.touch(Down, 2, 410.0, 10.0);
    assert_eq!(r.capture, Some(f.ov_btn), "a press inside the modal works");
}

#[test]
fn targeted_events_pass_through_untouched_and_steady_state_allocates_nothing() {
    assert_counts_only_this_thread();
    let mut f = Fx::new(None);
    let mut raws = EventBatchBuf::with_capacity(8, 0);
    let plan = [
        (Move, NV_POINTER_TYPE_MOUSE, 1, 10.0, 10.0),
        (Down, NV_POINTER_TYPE_MOUSE, 1, 10.0, 10.0),
        (Move, NV_POINTER_TYPE_MOUSE, 1, 210.0, 10.0),
        (Up, NV_POINTER_TYPE_MOUSE, 1, 210.0, 10.0),
        (Down, NV_POINTER_TYPE_TOUCH, 4, 5.0, 110.0),
        (Move, NV_POINTER_TYPE_TOUCH, 4, 150.0, 110.0),
        (Up, NV_POINTER_TYPE_TOUCH, 4, 150.0, 110.0),
        (Leave, NV_POINTER_TYPE_MOUSE, 1, 900.0, 0.0),
    ];
    for (k, ty, id, x, y) in plan {
        raws.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(1), event: k, x, y, pointer_id: id, buttons: 0, pointer_type: ty, flags: EventFlags::EMPTY });
    }
    let run = |f: &mut Fx| {
        for ev in raws.as_validated().iter() {
            f.out.clear();
            let _ = f.scene.resolve_pointer(&f.store, &ev, &mut f.out);
        }
    };
    run(&mut f);
    run(&mut f);
    let (probe, n) = count_allocs(|| Box::new(1u8));
    assert!(n >= 1);
    drop(probe);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            run(&mut f);
        }
    });
    assert_eq!(allocs, 0, "steady-state pointer resolution allocated {allocs} times");
}

#[test]
fn click_count_tracks_double_and_triple_clicks_with_os_timeout_and_slop() {
    let mut f = Fx::new(None);
    f.scene.set_gesture_settings(nativeview_abi::runtime::NvGestureSettings {
        double_tap_ms: nativeview_abi::DurationMs(250),
        mouse_drag_slop_px: 4.0,
        ..Default::default()
    });
    let click_at = |f: &mut Fx, ts_ms: u64, x: f32, y: f32| -> (u32, u32) {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(ts_ms * 1_000), event: Down, x, y, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
        f.out.clear();
        let down = f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).unwrap(), &mut f.out).unwrap();
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs((ts_ms + 10) * 1_000), event: Up, x, y, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
        f.out.clear();
        let _ = f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).unwrap(), &mut f.out).unwrap();
        let press_detail = f.out.as_validated().iter().find(|e| e.interaction() == Some(Press)).unwrap().click_count();
        (down.click_count, press_detail)
    };
    assert_eq!(click_at(&mut f, 100, 10.0, 10.0), (1, 1));
    assert_eq!(click_at(&mut f, 200, 12.0, 11.0), (2, 2));
    assert_eq!(click_at(&mut f, 300, 11.0, 12.0), (3, 3));
    // Past double_tap_ms resets to 1.
    assert_eq!(click_at(&mut f, 700, 11.0, 12.0), (1, 1));
    // Past slop resets to 1.
    assert_eq!(click_at(&mut f, 750, 30.0, 12.0), (1, 1));
    // Different target resets to 1.
    assert_eq!(click_at(&mut f, 800, 210.0, 12.0), (1, 1));
}

#[test]
fn right_click_and_context_menu_keys_synthesize_context_menu_and_respect_modal() {
    let mut f = Fx::new(None);
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).listeners(all_pointer_events().with(InteractionEvent::ContextMenu));
        tx.commit_into(&mut changes);
    }
    let send_btn2 = |f: &mut Fx, phase: InteractionEvent, x: f32, y: f32, buttons: u16| -> PointerResolution {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(10_000), event: phase, x, y, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY.with_pointer_button(2) });
        f.out.clear();
        f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).unwrap(), &mut f.out).unwrap()
    };
    let _ = send_btn2(&mut f, Down, 20.0, 25.0, 2);
    let r = send_btn2(&mut f, Up, 20.0, 25.0, 0);
    assert!(r.outcome.contains(O::CONSUMED));
    let cm = f.out.as_validated().iter().find(|e| e.interaction() == Some(InteractionEvent::ContextMenu));
    assert_eq!(cm.map(|e| (e.node(), e.x(), e.y())), Some((f.a, 20.0, 25.0)));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(Press)), "right-click never emits Press");

    // Chorded Left+Right click (both orders) must NOT synthesize ContextMenu.
    let send_btn = |f: &mut Fx, phase: InteractionEvent, button: u8, buttons: u16| {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(15_000), event: phase, x: 20.0, y: 25.0, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY.with_pointer_button(button) });
        f.out.clear();
        f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).unwrap(), &mut f.out).unwrap()
    };
    let _ = send_btn(&mut f, Down, 0, 1);
    let _ = send_btn(&mut f, Down, 2, 3);
    let _ = send_btn(&mut f, Up, 0, 2);
    let r_chord1 = send_btn(&mut f, Up, 2, 0);
    assert!(!r_chord1.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));

    let _ = send_btn(&mut f, Down, 2, 2);
    let _ = send_btn(&mut f, Down, 0, 3);
    let _ = send_btn(&mut f, Up, 0, 2);
    let r_chord2 = send_btn(&mut f, Up, 2, 0);
    assert!(!r_chord2.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));

    // Right-click over a disabled subtree must NOT synthesize ContextMenu.
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).disabled(true);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
    }
    let _ = send_btn2(&mut f, Down, 20.0, 25.0, 2);
    let r_dis = send_btn2(&mut f, Up, 20.0, 25.0, 0);
    assert!(!r_dis.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).disabled(false);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
    }

    // Keyboard ContextMenu / Shift+F10 targets focused node at its layout box center.
    let _ = f.scene.set_focus_in_store(&f.store, Some(f.a), nativeview_tables::interaction::FocusModality::Keyboard);
    let mut key_buf = EventBatchBuf::with_capacity(2, 16);
    key_buf.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: NodeId::ROOT, timestamp: TimestampUs(20_000), key: "ContextMenu", code: "ContextMenu", flags: EventFlags::EMPTY, key_code: 0 });
    key_buf.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: NodeId::ROOT, timestamp: TimestampUs(21_000), key: "F10", code: "F10", flags: EventFlags::MOD_SHIFT, key_code: 0 });
    for key in key_buf.as_validated().iter() {
        assert!(f.scene.synthesize_context_menu_key(&f.store, &key, &mut f.out));
        let ev = f.out.as_validated().get(0).unwrap();
        assert_eq!((ev.interaction(), ev.node(), ev.x(), ev.y()), (Some(InteractionEvent::ContextMenu), f.a, 50.0, 25.0));
    }

    // Right-click outside an open modal is blocked by MODAL_BARRIER (no background ContextMenu).
    let mut fm = Fx::new(Some((OverlayLayer::Modal, OverlayFlags::OPEN)));
    {
        let mut changes = ChangeSet::default();
        let mut tx = fm.store.tx();
        tx.edit::<Interaction>(fm.a).listeners(all_pointer_events().with(InteractionEvent::ContextMenu));
        tx.commit_into(&mut changes);
    }
    let r_down = send_btn2(&mut fm, Down, 20.0, 25.0, 2);
    assert_eq!((r_down.outcome, fm.out.len()), (O::MODAL_BARRIER, 0));
    let r_up = send_btn2(&mut fm, Up, 20.0, 25.0, 0);
    assert_eq!((r_up.outcome, fm.out.len()), (O::MODAL_BARRIER, 0));
}
