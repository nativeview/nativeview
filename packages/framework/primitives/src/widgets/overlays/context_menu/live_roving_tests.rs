//! Pass 7 TDD regressions for `ContextMenu` live roving synchronization (`P2-1` and `P2-2`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_context_menu::MenuActionAttributes;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyView, ChildrenFn, Prop, ReactiveSurface, Text};

use super::super::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use crate::presentation::PresentationPolicy;

fn key_ev(node: nativeview_abi::NodeId, key: &'static str, ts: u64) -> KeyEventInput<'static> {
    KeyEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags: EventFlags::EMPTY,
        key_code: 0,
    }
}

fn mouse_enter(node: nativeview_abi::NodeId, ts: u64) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            node,
            TimestampUs(ts),
            InteractionEvent::PointerEnter,
            10.0,
            10.0,
        )
    }
}

fn open_cm(s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64) {
    let trig = s.store().get_by_test_id("cm-trig").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trig, TimestampUs(*f), 10.0, 10.0);
    s.dispatch_events(b.as_validated());
    *f += 1;
    s.commit_to(FrameId(*f), h).unwrap();
}

fn send_key(
    s: &mut ReactiveSurface,
    h: &mut HeadlessBackend,
    f: &mut u64,
    node: nativeview_abi::NodeId,
    key: &'static str,
) {
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(node, key, *f + 1));
    s.dispatch_events(b.as_validated());
    *f += 1;
    s.commit_to(FrameId(*f), h).unwrap();
}

fn hover_node(
    s: &mut ReactiveSurface,
    h: &mut HeadlessBackend,
    f: &mut u64,
    node: nativeview_abi::NodeId,
) {
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_enter(node, *f + 1));
    s.dispatch_events(b.as_validated());
    *f += 1;
    s.commit_to(FrameId(*f), h).unwrap();
}

/// P2-1 regression: in a mode-toggle menu `[one, start(enabled), stop(HIDDEN)]`, updating `start`
/// and unhiding `stop` in the same batch before `ArrowDown` focuses `stop` must preserve focus on
/// `stop` through flush even though `start`'s `update_item_flags` effect runs before `stop`'s.
#[test]
fn context_menu_mode_toggle_same_batch_unhide_preserves_focus_across_earlier_sibling_flush() {
    for start_next in [MenuActionAttributes::DISABLED, MenuActionAttributes::DESTRUCTIVE] {
        let start_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
        let stop_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
        let (start_view, stop_view) = (Rc::clone(&start_slot), Rc::clone(&stop_slot));
        let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let start_attr = LocalSignal::new(MenuActionAttributes::default());
            let stop_attr = LocalSignal::new(MenuActionAttributes::HIDDEN);
            *start_view.borrow_mut() = Some(start_attr);
            *stop_view.borrow_mut() = Some(stop_attr);
            Root::builder()
                .presentation(PresentationPolicy::custom())
                .children(AnyView::new((
                    Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("T"))).build(),
                    Content::builder()
                        .test_id("cm-content")
                        .children(ChildrenFn::new(move || {
                            AnyView::new((
                                Item::builder().test_id("one").children(AnyView::new(Text("One"))).build(),
                                Item::builder()
                                    .test_id("start")
                                    .attributes(Prop::Derived(Box::new(move || start_attr.get())))
                                    .children(AnyView::new(Text("Start")))
                                    .build(),
                                Item::builder()
                                    .test_id("stop")
                                    .attributes(Prop::Derived(Box::new(move || stop_attr.get())))
                                    .children(AnyView::new(Text("Stop")))
                                    .build(),
                            ))
                        }))
                        .build(),
                )))
                .build()
        });
        let mut h = HeadlessBackend::new();
        let mut f = 1u64;
        s.commit_to(FrameId(f), &mut h).unwrap();
        open_cm(&mut s, &mut h, &mut f);

        let content = s.store().get_by_test_id("cm-content").unwrap();
        let one = s.store().get_by_test_id("one").unwrap();
        let start = s.store().get_by_test_id("start").unwrap();
        let stop = s.store().get_by_test_id("stop").unwrap();
        let start_attr = start_slot.borrow().unwrap();
        let stop_attr = stop_slot.borrow().unwrap();

        // Focus `start`.
        send_key(&mut s, &mut h, &mut f, content, "ArrowDown");
        send_key(&mut s, &mut h, &mut f, one, "ArrowDown");
        assert!(s.store().try_row::<Interaction>(start).unwrap().autofocus());

        // Same batch: mutate `start` AND unhide `stop`, then press ArrowDown BEFORE flush.
        s.run_in_runtime(|| {
            let _ = start_attr.try_set(start_next);
            let _ = stop_attr.try_set(MenuActionAttributes::default());
        });
        send_key(&mut s, &mut h, &mut f, start, "ArrowDown");

        assert!(
            s.store().try_row::<Interaction>(stop).unwrap().autofocus(),
            "P2-1 ({start_next:?}): flush of earlier sibling `start` must not clobber focus on newly unhidden `stop`"
        );
        assert!(
            !s.store().try_row::<Interaction>(one).unwrap().autofocus(),
            "P2-1 ({start_next:?}): focus must not reset to `one`"
        );
    }
}

/// P2-2 regression:
/// 1. `focus_first()` honors live un-flushed disable AND live re-enable of the first submenu item.
/// 2. Container-dispatched `Enter` and `open_key` (`explicit_item_id == None`) sync live roving
///    state so a flushed-disabled active item/trigger re-enabled in the same batch activates/opens.
#[test]
fn context_menu_focus_first_and_container_keydown_sync_live_roving() {
    let two_hits = Rc::new(Cell::new(0u32));
    let two_hits_view = Rc::clone(&two_hits);
    let two_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
    let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let link1_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
    let (two_view, share_view, link1_view) = (
        Rc::clone(&two_attr_slot),
        Rc::clone(&share_dis_slot),
        Rc::clone(&link1_attr_slot),
    );

    let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let two_attr = LocalSignal::new(MenuActionAttributes::default());
        let share_dis = Signal::new(false);
        let link1_attr = LocalSignal::new(MenuActionAttributes::default());
        *two_view.borrow_mut() = Some(two_attr);
        *share_view.borrow_mut() = Some(share_dis);
        *link1_view.borrow_mut() = Some(link1_attr);
        let th = Rc::clone(&two_hits_view);
        Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("T"))).build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        let th2 = Rc::clone(&th);
                        AnyView::new((
                            Item::builder().test_id("one").children(AnyView::new(Text("One"))).build(),
                            Item::builder()
                                .test_id("two")
                                .attributes(Prop::Derived(Box::new(move || two_attr.get())))
                                .on_select(move |()| th2.set(th2.get() + 1))
                                .children(AnyView::new(Text("Two")))
                                .build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("share")
                                        .disabled(Prop::Derived(Box::new(move || share_dis.get())))
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("share-sub")
                                        .children(ChildrenFn::new(move || {
                                            AnyView::new((
                                                Item::builder()
                                                    .test_id("link1")
                                                    .attributes(Prop::Derived(Box::new(move || link1_attr.get())))
                                                    .children(AnyView::new(Text("Link 1")))
                                                    .build(),
                                                Item::builder()
                                                    .test_id("link2")
                                                    .children(AnyView::new(Text("Link 2")))
                                                    .build(),
                                            ))
                                        }))
                                        .build(),
                                )))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut h = HeadlessBackend::new();
    let mut f = 1u64;
    s.commit_to(FrameId(f), &mut h).unwrap();
    open_cm(&mut s, &mut h, &mut f);

    let two_attr = two_attr_slot.borrow().unwrap();
    let share_dis = share_dis_slot.borrow().unwrap();
    let link1_attr = link1_attr_slot.borrow().unwrap();
    let share = s.store().get_by_test_id("share").unwrap();

    // (1a) `focus_first`: hover-open `share`, mark `link1` DISABLED un-flushed, press ArrowRight
    // on `share` -> must focus `link2` (and keep focus on `link2` after flush, not drop to `share`).
    hover_node(&mut s, &mut h, &mut f, share);
    assert!(s.store().find_by_test_id("share-sub").is_some());
    let link1 = s.store().get_by_test_id("link1").unwrap();
    let link2 = s.store().get_by_test_id("link2").unwrap();

    s.run_in_runtime(|| { let _ = link1_attr.try_set(MenuActionAttributes::DISABLED); });
    send_key(&mut s, &mut h, &mut f, share, "ArrowRight");
    assert!(
        s.store().try_row::<Interaction>(link2).unwrap().autofocus(),
        "P2-2 (1a): focus_first must skip un-flushed disabled `link1` and focus `link2`"
    );

    // (1b) `focus_first`: `link1` is now flushed DISABLED. Hover back to `share`, then live
    // re-enable `link1` un-flushed before ArrowRight -> must focus `link1` instead of skipping it!
    hover_node(&mut s, &mut h, &mut f, share);
    s.run_in_runtime(|| { let _ = link1_attr.try_set(MenuActionAttributes::default()); });
    send_key(&mut s, &mut h, &mut f, share, "ArrowRight");
    assert!(
        s.store().try_row::<Interaction>(link1).unwrap().autofocus(),
        "P2-2 (1b): focus_first must pick un-flushed live re-enabled `link1`"
    );

    // (2a) Container `Enter` (`explicit_item_id == None`): focus `two`, flush `DISABLED`, then
    // live re-enable `two` un-flushed and dispatch `Enter` to `cm-content` -> activates `two`!
    let content = s.store().get_by_test_id("cm-content").unwrap();
    let two = s.store().get_by_test_id("two").unwrap();
    hover_node(&mut s, &mut h, &mut f, two);
    s.run_in_runtime(|| { let _ = two_attr.try_set(MenuActionAttributes::DISABLED); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();

    s.run_in_runtime(|| { let _ = two_attr.try_set(MenuActionAttributes::default()); });
    send_key(&mut s, &mut h, &mut f, content, "Enter");
    assert_eq!(
        two_hits.get(),
        1,
        "P2-2 (2a): container Enter must sync live roving and activate re-enabled active `two`"
    );

    // (2b) Container `open_key` (`explicit_item_id == None`): reopen menu, highlight `share`,
    // flush `share` disabled, then live re-enable `share` un-flushed and send ArrowRight to
    // `cm-content` -> must open `share-sub`!
    open_cm(&mut s, &mut h, &mut f);
    let content = s.store().get_by_test_id("cm-content").unwrap();
    let share = s.store().get_by_test_id("share").unwrap();
    send_key(&mut s, &mut h, &mut f, content, "End");
    assert!(s.store().try_row::<Interaction>(share).unwrap().autofocus());

    s.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();

    s.run_in_runtime(|| { let _ = share_dis.try_set(false); });
    send_key(&mut s, &mut h, &mut f, content, "ArrowRight");
    assert!(
        s.store().find_by_test_id("share-sub").is_some(),
        "P2-2 (2b): container open_key must sync live roving and open re-enabled active `share`"
    );
}
