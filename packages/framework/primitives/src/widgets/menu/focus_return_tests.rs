//! Pass 7 TDD regression for `MenuLevelKbd` stale `returning_to` clearing (`P3-1`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

use crate::menu::sub::MenuLevel;
use crate::menu::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};

fn mouse_ev(node: nativeview_abi::NodeId, event: InteractionEvent, ts: u64) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts), event, 0.0, 0.0)
    }
}

/// P3-1 regression: closing `sub-a` via `open_submenu("nonexistent")` leaves `active_child = None`
/// while arming `returning_to = Some(sub_a.open)`.
/// 1. `focus_trigger(sub_a.open, "trig-a")` while `!has_other_child` must clear `returning_to` so
///    a subsequent programmatic `open_submenu("sub-b")` + deliberate `Focus(trig-a)` closes `sub-b`.
/// 2. Opening `sub-b` directly via `activate_child` (`prev.is_none()`, `!same`) when no prior
///    `Focus(trig-a)` arrived must also clear stale `returning_to`, while `PointerDown + Press`
///    on the same sibling (`same == true`) still preserves `returning_to`.
#[test]
fn stale_returning_to_cleared_on_no_other_child_focus_and_fresh_activate_child() {
    let root_lvl_slot: Rc<RefCell<Option<MenuLevel>>> = Rc::default();
    let root_cap = Rc::clone(&root_lvl_slot);
    let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rcap = Rc::clone(&root_cap);
        Root::builder()
            .default_open(true)
            .children(AnyView::new((
                Trigger::builder().test_id("m-trig").children(AnyView::new(Text("O"))).build(),
                Content::builder()
                    .test_id("m-root")
                    .children(ChildrenFn::new(move || {
                        *rcap.borrow_mut() = nativeview_reactive::try_use_context::<MenuLevel>();
                        let mk = |sid: &'static str, tid: &'static str, cid: &'static str| {
                            Sub::builder()
                                .id(sid)
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id(tid)
                                        .children(AnyView::new(Text(sid)))
                                        .build(),
                                    SubContent::builder()
                                        .test_id(cid)
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder().children(AnyView::new(Text("X"))).build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build()
                        };
                        AnyView::new((
                            mk("sub-a", "trig-a", "cont-a"),
                            mk("sub-b", "trig-b", "cont-b"),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut h = HeadlessBackend::new();
    let mut f = 1u64;
    s.commit_to(FrameId(f), &mut h).unwrap();
    let trig_a = s.store().get_by_test_id("trig-a").unwrap();
    let trig_b = s.store().get_by_test_id("trig-b").unwrap();
    let root_lvl = root_lvl_slot.borrow().clone().unwrap();

    // Path 1: sub-a open -> open_submenu("nonexistent") -> Focus(trig-a) while !has_other_child
    // -> programmatic open_submenu("sub-b") -> deliberate Focus(trig-a) MUST close cont-b!
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_a, InteractionEvent::PointerEnter, 10));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_some());

    s.run_in_runtime(|| {
        let _ = root_lvl.open_sub.try_set(Some("nonexistent".to_owned()));
    });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_none());

    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(20));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();

    s.run_in_runtime(|| {
        let _ = root_lvl.open_sub.try_set(Some("sub-b".to_owned()));
    });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-b").is_some());

    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(30));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(
        s.store().find_by_test_id("cont-b").is_none(),
        "P3-1 (Path 1): Focus(trig-a) while !has_other_child must clear stale returning_to"
    );

    // Path 2: sub-a open -> open_submenu("nonexistent") (no Focus arrives) -> hover trig-b
    // (`activate_child` with prev == None, !same) -> deliberate Focus(trig-a) MUST close cont-b!
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_a, InteractionEvent::PointerEnter, 40));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_some());

    s.run_in_runtime(|| {
        let _ = root_lvl.open_sub.try_set(Some("nonexistent".to_owned()));
    });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_none());

    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_b, InteractionEvent::PointerEnter, 50));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-b").is_some());

    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(60));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(
        s.store().find_by_test_id("cont-b").is_none(),
        "P3-1 (Path 2): fresh activate_child (prev == None, !same) must clear stale returning_to"
    );
}
