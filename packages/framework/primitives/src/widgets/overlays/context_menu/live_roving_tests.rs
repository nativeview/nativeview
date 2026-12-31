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

use super::super::{Accessory, Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use super::MenuLevelContext;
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

/// P2-1 regression: `clear_active()` and `clear_active_of()` must clear stale disabled
/// `active_index` and `cleared == false` even when `active_id()` is `None` (all 4 reproducers),
/// while staying zero-write when already cleared.
#[test]
fn context_menu_clear_active_and_clear_active_of_clear_disabled_and_unmounted_roving() {
    use nativeview_reactive::{FlushMode, ReactiveRuntime, create_effect};
    use nativeview_view::Show;

    // Zero spurious roving writes when already cleared.
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let lvl = MenuLevelContext::new(None, None);
        let writes = Rc::new(Cell::new(0u32));
        let (w_eff, l_eff) = (Rc::clone(&writes), lvl.clone());
        create_effect(move || {
            let _ = l_eff.roving.try_with(|r| (r.active_index(), r.is_cleared()));
            w_eff.set(w_eff.get() + 1);
        });
        assert_eq!(writes.get(), 1);
        lvl.clear_active();
        assert_eq!(writes.get(), 1, "clear_active on already-cleared level must be zero-write");
    });

    let one_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
    let link1_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
    let ready_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let (one_v, link1_v, ready_v) = (
        Rc::clone(&one_attr_slot),
        Rc::clone(&link1_attr_slot),
        Rc::clone(&ready_slot),
    );

    let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let one_attr = LocalSignal::new(MenuActionAttributes::default());
        let link1_attr = LocalSignal::new(MenuActionAttributes::default());
        let ready = Signal::new(false);
        *one_v.borrow_mut() = Some(one_attr);
        *link1_v.borrow_mut() = Some(link1_attr);
        *ready_v.borrow_mut() = Some(ready);
        Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("T"))).build(),
                Accessory::builder().children(ChildrenFn::new(|| AnyView::new(Text("Acc")))).build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder()
                                .test_id("one")
                                .attributes(Prop::Derived(Box::new(move || one_attr.get())))
                                .children(AnyView::new(Text("One")))
                                .build(),
                            Item::builder().test_id("two").children(AnyView::new(Text("Two"))).build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id("share").children(AnyView::new(Text("Share"))).build(),
                                    SubContent::builder()
                                        .test_id("share-sub")
                                        .children(ChildrenFn::new(move || {
                                            AnyView::new((
                                                Item::builder()
                                                    .test_id("link1")
                                                    .attributes(Prop::Derived(Box::new(move || link1_attr.get())))
                                                    .children(AnyView::new(Text("L1")))
                                                    .build(),
                                                Item::builder().test_id("link2").children(AnyView::new(Text("L2"))).build(),
                                            ))
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("deferred")
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id("deferred").children(AnyView::new(Text("Def"))).build(),
                                    SubContent::builder()
                                        .test_id("def-sub")
                                        .children(ChildrenFn::new(move || {
                                            AnyView::new(Show::new(
                                                Prop::Derived(Box::new(move || ready.get())),
                                                || AnyView::new(Item::builder().test_id("def-item").children(AnyView::new(Text("D"))).build()),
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

    let one_attr = one_attr_slot.borrow().unwrap();
    let link1_attr = link1_attr_slot.borrow().unwrap();
    let ready = ready_slot.borrow().unwrap();
    let one = s.store().get_by_test_id("one").unwrap();
    let two = s.store().get_by_test_id("two").unwrap();
    let share = s.store().get_by_test_id("share").unwrap();
    let deferred = s.store().get_by_test_id("deferred").unwrap();
    let content = s.store().get_by_test_id("cm-content").unwrap();
    let stack = s.store().parent(content).unwrap();
    let accessory = s.store().children(stack)[1];

    // Repro 1: active submenu item disabled -> hover-back to SubTrigger -> re-enabling OR hiding
    // must NOT resurrect child highlight; closing & re-hovering opens unhighlighted.
    for follow_attr in [MenuActionAttributes::default(), MenuActionAttributes::HIDDEN] {
        s.run_in_runtime(|| { let _ = link1_attr.try_set(MenuActionAttributes::default()); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        send_key(&mut s, &mut h, &mut f, share, "ArrowRight");
        let link1 = s.store().get_by_test_id("link1").unwrap();
        let link2 = s.store().get_by_test_id("link2").unwrap();
        assert!(s.store().try_row::<Interaction>(link1).unwrap().autofocus());

        s.run_in_runtime(|| { let _ = link1_attr.try_set(MenuActionAttributes::DISABLED); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        hover_node(&mut s, &mut h, &mut f, share);
        assert!(s.store().try_row::<Interaction>(share).unwrap().autofocus());

        s.run_in_runtime(|| { let _ = link1_attr.try_set(follow_attr); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        assert!(
            s.store().try_row::<Interaction>(share).unwrap().autofocus(),
            "P2-1 (Repro 1, {follow_attr:?}): child must not steal focus back from `share`"
        );
        assert!(!s.store().try_row::<Interaction>(link1).unwrap().autofocus());
        assert!(!s.store().try_row::<Interaction>(link2).unwrap().autofocus());

        hover_node(&mut s, &mut h, &mut f, two);
        s.run_in_runtime(|| { let _ = link1_attr.try_set(MenuActionAttributes::default()); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        hover_node(&mut s, &mut h, &mut f, share);
        let link1 = s.store().get_by_test_id("link1").unwrap();
        assert!(
            !s.store().try_row::<Interaction>(link1).unwrap().autofocus(),
            "P2-1 (Repro 1, {follow_attr:?}): re-hovering `share` must open unhighlighted"
        );
        hover_node(&mut s, &mut h, &mut f, two);
    }

    // Repro 2: empty/deferred Sub keyboard-open (`focus_first`, `cleared=false`) -> close
    // (`clear_active` while items == []) -> items become ready -> hover-open stays unhighlighted.
    send_key(&mut s, &mut h, &mut f, deferred, "ArrowRight");
    assert!(s.store().find_by_test_id("def-sub").is_some());
    send_key(&mut s, &mut h, &mut f, deferred, "ArrowLeft");
    assert!(s.store().find_by_test_id("def-sub").is_none());
    s.run_in_runtime(|| { let _ = ready.try_set(true); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    hover_node(&mut s, &mut h, &mut f, deferred);
    let def_item = s.store().get_by_test_id("def-item").unwrap();
    assert!(
        !s.store().try_row::<Interaction>(def_item).unwrap().autofocus(),
        "P2-1 (Repro 2): hover-opening deferred sub after empty keyboard-open+close must not steal focus"
    );
    hover_node(&mut s, &mut h, &mut f, two);

    // Repro 3: same-batch keyboard-open (ArrowRight before SubContent mounts) + same-batch close
    // (ArrowLeft) -> later hovering `share` opens unhighlighted.
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(share, "ArrowRight", f + 1));
    b.push_key(InteractionEvent::KeyDown, key_ev(share, "ArrowLeft", f + 2));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("share-sub").is_none());
    hover_node(&mut s, &mut h, &mut f, share);
    let link1 = s.store().get_by_test_id("link1").unwrap();
    assert!(
        !s.store().try_row::<Interaction>(link1).unwrap().autofocus(),
        "P2-1 (Repro 3): same-batch ArrowRight+ArrowLeft must not leave hover-open highlighted"
    );
    hover_node(&mut s, &mut h, &mut f, two);

    // Repro 4a: root active item disabled -> hover Accessory (`leave_rows`) -> re-enabling OR
    // hiding must NOT steal focus back.
    for follow_attr in [MenuActionAttributes::default(), MenuActionAttributes::HIDDEN] {
        s.run_in_runtime(|| { let _ = one_attr.try_set(MenuActionAttributes::default()); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        hover_node(&mut s, &mut h, &mut f, one);
        assert!(s.store().try_row::<Interaction>(one).unwrap().autofocus());

        s.run_in_runtime(|| { let _ = one_attr.try_set(MenuActionAttributes::DISABLED); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        hover_node(&mut s, &mut h, &mut f, accessory);

        s.run_in_runtime(|| { let _ = one_attr.try_set(follow_attr); });
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        assert!(
            !s.store().try_row::<Interaction>(one).unwrap().autofocus()
                && !s.store().try_row::<Interaction>(two).unwrap().autofocus(),
            "P2-1 (Repro 4a, {follow_attr:?}): Accessory leave_rows must prevent focus steal"
        );
    }

    // Repro 4b: root active item disabled in same batch + PointerLeave (`clear_active_of`) ->
    // re-enabling must NOT resurrect highlight on `one`.
    s.run_in_runtime(|| { let _ = one_attr.try_set(MenuActionAttributes::default()); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    hover_node(&mut s, &mut h, &mut f, one);
    s.run_in_runtime(|| { let _ = one_attr.try_set(MenuActionAttributes::DISABLED); });
    // Trigger live roving sync (without flushing) so `roving[0].disabled == true` while `PointerLeave` fires.
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(content, "Enter", f + 1));
    b.push_pointer(PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, one, TimestampUs(f + 2), InteractionEvent::PointerLeave, 10.0, 10.0)
    });
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    s.run_in_runtime(|| { let _ = one_attr.try_set(MenuActionAttributes::default()); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(
        !s.store().try_row::<Interaction>(one).unwrap().autofocus(),
        "P2-1 (Repro 4b): PointerLeave on same-batch disabled row must clear stale active_index"
    );
}
