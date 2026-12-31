//! TDD integration tests for compound `menu::{Sub, SubTrigger, SubContent}` with `HoverCorridor`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::menu::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use nativeview_tables::test_id::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

fn ptr(
    node: nativeview_abi::NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    ts_us: u64,
) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    }
}

fn build_menu(picked: Rc<RefCell<Vec<&'static str>>>) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        let picked = Rc::clone(&picked);
        Root::builder()
            .default_open(true)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("m-trigger")
                    .children(AnyView::new(Text("Actions")))
                    .build(),
                Content::builder()
                    .test_id("m-content")
                    .children(ChildrenFn::new(move || {
                        let picked = Rc::clone(&picked);
                        AnyView::new((
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("m-export-trigger")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("m-export-sub")
                                        .children(ChildrenFn::new(move || {
                                            let picked = Rc::clone(&picked);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("m-export-pdf")
                                                    .on_select(move |()| {
                                                        picked.borrow_mut().push("pdf");
                                                    })
                                                    .children(AnyView::new(Text("PDF")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("m-share-trigger")
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("m-share-sub")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("m-share-link")
                                                    .children(AnyView::new(Text("Copy Link")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    })
}

#[test]
fn menu_submenu_corridor_holds_diagonal_and_switches_on_straight_down_or_click() {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let mut surface = build_menu(Rc::clone(&picked));
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Hover Export -> opens Export submenu.
    let export_trig = surface.store().find_by_test_id("m-export-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export_trig, InteractionEvent::PointerEnter, 140.0, 116.0, 1_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let export_sub = surface
        .store()
        .find_by_test_id("m-export-sub")
        .expect("Export submenu opens on hover");

    // Supply layout rects.
    let mut b = EventBatchBuf::new();
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: export_trig,
        timestamp: TimestampUs(2_000),
        x: 40.0,
        y: 100.0,
        width: 150.0,
        height: 32.0,
    });
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: export_sub,
        timestamp: TimestampUs(2_000),
        x: 200.0,
        y: 100.0,
        width: 180.0,
        height: 200.0,
    });
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    // Diagonal cross over Share -> Export stays open!
    let share_trig = surface.store().find_by_test_id("m-share-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export_trig, InteractionEvent::PointerLeave, 150.0, 128.0, 10_000));
    b.push_pointer(ptr(share_trig, InteractionEvent::PointerEnter, 175.0, 155.0, 26_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("m-export-sub").is_some());
    assert!(surface.store().find_by_test_id("m-share-sub").is_none());

    // Full click (PointerDown + Press) on Share inside corridor -> immediate switch and STAYS open!
    let mut b = EventBatchBuf::new();
    b.push_pointer(PointerEventInput {
        buttons: 1,
        flags: EventFlags::EMPTY,
        ..ptr(share_trig, InteractionEvent::PointerDown, 175.0, 155.0, 30_000)
    });
    b.push_press(SurfaceId::ROOT, share_trig, TimestampUs(35_000), 175.0, 155.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("m-share-sub").is_some());
    assert!(surface.store().find_by_test_id("m-export-sub").is_none());
}

/// P1-1 regression: held auto-repeat `Escape`, `GoBack`, and `close_key` (`ArrowLeft` LTR /
/// `ArrowRight` RTL) on `ContextMenu` must be consumed (DefaultPrevented, never leaking to
/// ancestor listeners) both while a submenu is open and immediately post-close on root, while a
/// fresh `Escape` on root without an open submenu still bubbles for host close-request.
#[cfg(feature = "context-menu")]
#[test]
fn context_menu_held_repeat_close_keys_never_leak_to_ancestors_ltr_and_rtl() {
    use std::cell::Cell;

    use nativeview_abi::{KeyEventInput, KeyOutcome};
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_primitives::PresentationPolicy;
    use nativeview_primitives::context_menu as cm;
    use nativeview_view::{Node, TraitScope};

    for (lang, close_key) in [("en", "ArrowLeft"), ("ar", "ArrowRight")] {
        let ancestor_keys = Rc::new(Cell::new(0u32));
        let ak = Rc::clone(&ancestor_keys);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let ak = Rc::clone(&ak);
            let menu = Node::new()
                .test_id("ancestor")
                .on_key(InteractionEvent::KeyDown, move |_| {
                    ak.set(ak.get() + 1);
                })
                .child(
                    cm::Root::builder()
                        .presentation(PresentationPolicy::CUSTOM)
                        .children(AnyView::new((
                            cm::Trigger::builder()
                                .test_id("cm-trigger")
                                .children(AnyView::new(Text("Target")))
                                .build(),
                            cm::Content::builder()
                                .test_id("cm-content")
                                .children(ChildrenFn::new(|| {
                                    AnyView::new(
                                        cm::Sub::builder()
                                            .id("sub1")
                                            .children(AnyView::new((
                                                cm::SubTrigger::builder()
                                                    .test_id("more")
                                                    .children(AnyView::new(Text("More")))
                                                    .build(),
                                                cm::SubContent::builder()
                                                    .test_id("sub1-content")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new(
                                                            cm::Sub::builder()
                                                                .id("sub2")
                                                                .children(AnyView::new((
                                                                    cm::SubTrigger::builder()
                                                                        .test_id("deeper")
                                                                        .children(AnyView::new(Text("Deeper")))
                                                                        .build(),
                                                                    cm::SubContent::builder()
                                                                        .test_id("sub2-content")
                                                                        .children(ChildrenFn::new(|| {
                                                                            AnyView::new(
                                                                                cm::Item::builder()
                                                                                    .test_id("sub2-leaf")
                                                                                    .children(AnyView::new(Text("Leaf")))
                                                                                    .build(),
                                                                            )
                                                                        }))
                                                                        .build(),
                                                                )))
                                                                .build(),
                                                        )
                                                    }))
                                                    .build(),
                                            )))
                                            .build(),
                                    )
                                }))
                                .build(),
                        )))
                        .build(),
                );
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                menu,
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let send_key = |s: &mut ReactiveSurface,
                        h: &mut HeadlessBackend,
                        f: &mut u64,
                        node: nativeview_abi::NodeId,
                        key: &str,
                        flags: EventFlags|
         -> KeyOutcome {
            let mut b = EventBatchBuf::new();
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(*f + 10),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(b.as_validated());
            let outcome = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            outcome
        };

        let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
        let mut b = EventBatchBuf::new();
        b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 10.0, 10.0);
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let more = surface.store().find_by_test_id("more").unwrap();
        b.clear();
        b.push_pointer(ptr(more, InteractionEvent::PointerEnter, 10.0, 10.0, 2));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        let deeper = surface.store().find_by_test_id("deeper").unwrap();
        b.clear();
        b.push_pointer(ptr(deeper, InteractionEvent::PointerEnter, 40.0, 10.0, 3));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("sub2-content").is_some());

        // Fresh close_key closes sub2 only.
        assert_eq!(
            send_key(&mut surface, &mut headless, &mut frame, deeper, close_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: fresh {close_key} must prevent default"
        );
        assert!(surface.store().find_by_test_id("sub2-content").is_none());
        assert!(surface.store().find_by_test_id("sub1-content").is_some());
        assert_eq!(ancestor_keys.get(), 0);

        // Held repeat Escape / GoBack / close_key while sub1 is open must be consumed and keep sub1 open.
        for key in ["Escape", "GoBack", close_key] {
            assert_eq!(
                send_key(&mut surface, &mut headless, &mut frame, deeper, key, EventFlags::MOD_REPEAT),
                KeyOutcome::DefaultPrevented,
                "{lang}: repeat {key} while sub1 open must be consumed"
            );
            assert!(surface.store().find_by_test_id("sub1-content").is_some());
            assert_eq!(ancestor_keys.get(), 0, "{lang}: repeat {key} leaked to ancestor");
        }

        // Fresh Escape closes sub1; post-close held repeat Escape/GoBack/close_key on root must still be consumed!
        assert_eq!(
            send_key(&mut surface, &mut headless, &mut frame, deeper, "Escape", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("sub1-content").is_none());
        assert!(surface.store().find_by_test_id("cm-content").is_some());
        for key in ["Escape", "GoBack", close_key] {
            assert_eq!(
                send_key(&mut surface, &mut headless, &mut frame, more, key, EventFlags::MOD_REPEAT),
                KeyOutcome::DefaultPrevented,
                "{lang}: post-close repeat {key} on root must be consumed"
            );
            assert!(surface.store().find_by_test_id("cm-content").is_some());
            assert_eq!(ancestor_keys.get(), 0, "{lang}: post-close repeat {key} leaked to ancestor");
        }

        // Control: fresh Escape on root with no open submenu still bubbles to host close-request.
        assert_eq!(
            send_key(&mut surface, &mut headless, &mut frame, more, "Escape", EventFlags::EMPTY),
            KeyOutcome::Unconsumed
        );
        assert_eq!(ancestor_keys.get(), 1);
    }
}

/// P2-1 & P3-3 regression for `ContextMenu`:
/// 1. `Space` / `Enter` on a newly opened `ContextMenu` with no highlighted row must still
///    prevent default and stop propagation so the page behind never scrolls.
/// 2. Held auto-repeat `open_key` (`ArrowRight` LTR / `ArrowLeft` RTL) must be consumed without
///    cascading open multiple nested submenus.
#[cfg(feature = "context-menu")]
#[test]
fn context_menu_space_unhighlighted_prevents_default_and_repeat_open_key_never_cascades() {
    use std::cell::Cell;

    use nativeview_abi::{KeyEventInput, KeyOutcome};
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_primitives::PresentationPolicy;
    use nativeview_primitives::context_menu as cm;
    use nativeview_view::{Node, TraitScope};

    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let ancestor_keys = Rc::new(Cell::new(0u32));
        let ak = Rc::clone(&ancestor_keys);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let ak = Rc::clone(&ak);
            let menu = Node::new()
                .test_id("ancestor")
                .on_key(InteractionEvent::KeyDown, move |_| {
                    ak.set(ak.get() + 1);
                })
                .child(
                    cm::Root::builder()
                        .presentation(PresentationPolicy::CUSTOM)
                        .children(AnyView::new((
                            cm::Trigger::builder()
                                .test_id("cm-trigger")
                                .children(AnyView::new(Text("Target")))
                                .build(),
                            cm::Content::builder()
                                .test_id("cm-content")
                                .children(ChildrenFn::new(|| {
                                    AnyView::new(
                                        cm::Sub::builder()
                                            .id("sub1")
                                            .children(AnyView::new((
                                                cm::SubTrigger::builder()
                                                    .test_id("more")
                                                    .children(AnyView::new(Text("More")))
                                                    .build(),
                                                cm::SubContent::builder()
                                                    .test_id("sub1-content")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new(
                                                            cm::Sub::builder()
                                                                .id("sub2")
                                                                .children(AnyView::new((
                                                                    cm::SubTrigger::builder()
                                                                        .test_id("deeper")
                                                                        .children(AnyView::new(Text("Deeper")))
                                                                        .build(),
                                                                    cm::SubContent::builder()
                                                                        .test_id("sub2-content")
                                                                        .children(ChildrenFn::new(|| {
                                                                            AnyView::new(
                                                                                cm::Item::builder()
                                                                                    .test_id("sub2-leaf")
                                                                                    .children(AnyView::new(Text("Leaf")))
                                                                                    .build(),
                                                                            )
                                                                        }))
                                                                        .build(),
                                                                )))
                                                                .build(),
                                                        )
                                                    }))
                                                    .build(),
                                            )))
                                            .build(),
                                    )
                                }))
                                .build(),
                        )))
                        .build(),
                );
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                menu,
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let send = |s: &mut ReactiveSurface,
                    h: &mut HeadlessBackend,
                    f: &mut u64,
                    node: nativeview_abi::NodeId,
                    key: &str,
                    flags: EventFlags|
         -> KeyOutcome {
            let mut b = EventBatchBuf::new();
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(*f + 10),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(b.as_validated());
            let outcome = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            outcome
        };

        let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
        let mut b = EventBatchBuf::new();
        b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 10.0, 10.0);
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        // P3-3: newly opened ContextMenu has NO highlighted row; Space & Enter must still be consumed!
        let content = surface.store().find_by_test_id("cm-content").unwrap();
        for key in [" ", "Space", "Enter"] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, content, key, EventFlags::EMPTY),
                KeyOutcome::DefaultPrevented,
                "{lang}: {key:?} on unhighlighted root must prevent default"
            );
            assert_eq!(ancestor_keys.get(), 0, "{lang}: {key:?} leaked to ancestor");
            assert!(surface.store().find_by_test_id("sub1-content").is_none());
        }

        // P2-1: Highlight `more`, open `sub1` with fresh open_key -> repeat open_key on `deeper` must NOT cascade `sub2`.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, content, "ArrowDown", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        let more = surface.store().find_by_test_id("more").unwrap();
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, more, open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("sub1-content").is_some());
        assert!(surface.store().find_by_test_id("sub2-content").is_none());

        let deeper = surface.store().find_by_test_id("deeper").unwrap();
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, deeper, open_key, EventFlags::MOD_REPEAT),
            KeyOutcome::DefaultPrevented,
            "{lang}: repeat {open_key} must be consumed"
        );
        assert!(
            surface.store().find_by_test_id("sub2-content").is_none(),
            "{lang}: held repeat {open_key} must NOT cascade open sub2"
        );
        assert_eq!(ancestor_keys.get(), 0);

        // Fresh open_key opens sub2 cleanly.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, deeper, open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("sub2-content").is_some());
    }
}

/// P2-3 + P3-1 regression: same-batch un-flushed disable of a pending sibling keeps `export` open,
/// and flushed `evict_pending_hover` clears `pending_hover` without canceling the active corridor.
#[cfg(feature = "context-menu")]
#[test]
fn context_menu_same_batch_unflushed_disable_keeps_open_sub_and_flushed_evict_preserves_corridor() {
    use nativeview_primitives::context_menu as cm;
    use nativeview_primitives::presentation::PresentationPolicy;
    use nativeview_reactive::Signal;
    use nativeview_view::Prop;

    let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let slot_view = Rc::clone(&share_dis_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let share_dis = Signal::new(false);
        *slot_view.borrow_mut() = Some(share_dis);
        cm::Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                cm::Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("Target"))).build(),
                cm::Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        let export_sub = cm::Sub::builder()
                            .id("export")
                            .children(AnyView::new((
                                cm::SubTrigger::builder().test_id("cm-export").children(AnyView::new(Text("Export"))).build(),
                                cm::SubContent::builder().test_id("cm-export-sub").children(ChildrenFn::new(|| {
                                    AnyView::new(cm::Item::builder().test_id("cm-export-pdf").children(AnyView::new(Text("PDF"))).build())
                                })).build(),
                            )))
                            .build();
                        let share_sub = cm::Sub::builder()
                            .id("share")
                            .children(AnyView::new((
                                cm::SubTrigger::builder()
                                    .test_id("cm-share")
                                    .disabled(Prop::Derived(Box::new(move || share_dis.get())))
                                    .children(AnyView::new(Text("Share")))
                                    .build(),
                                cm::SubContent::builder().test_id("cm-share-sub").children(ChildrenFn::new(|| {
                                    AnyView::new(cm::Item::builder().test_id("cm-share-link").children(AnyView::new(Text("Link"))).build())
                                })).build(),
                            )))
                            .build();
                        let other = cm::Item::builder().test_id("cm-other").children(AnyView::new(Text("Other"))).build();
                        AnyView::new((export_sub, share_sub, other))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let trig = surface.store().get_by_test_id("cm-trig").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trig, TimestampUs(1_000), 20.0, 20.0);
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let export = surface.store().get_by_test_id("cm-export").unwrap();
    let share = surface.store().get_by_test_id("cm-share").unwrap();
    let other = surface.store().get_by_test_id("cm-other").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export, InteractionEvent::PointerEnter, 100.0, 116.0, 2_000));
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    let export_sub = surface.store().get_by_test_id("cm-export-sub").unwrap();

    let mut b = EventBatchBuf::new();
    for (node, x, width, height) in [(export, 40.0, 160.0, 32.0), (export_sub, 204.0, 160.0, 160.0)] {
        b.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(3_000), x, y: 100.0, width, height,
        });
    }
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    let share_dis = share_dis_slot.borrow().unwrap();

    // P2-3: arm corridor -> hover Share -> disable Share WITHOUT flushing -> dwell fires -> Export stays open.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export, InteractionEvent::PointerLeave, 140.0, 132.0, 4_000));
    b.push_pointer(ptr(share, InteractionEvent::PointerEnter, 152.0, 142.0, 8_000));
    surface.dispatch_events(b.as_validated());
    surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    std::thread::sleep(std::time::Duration::from_millis(360));
    let _ = surface.poll_work(std::task::Waker::noop());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("cm-export-sub").is_some(), "P2-3: un-flushed disable must keep Export open");
    assert!(surface.store().find_by_test_id("cm-share-sub").is_none(), "P2-3: disabled Share must never open");

    // P3-1: re-enable Share -> arm corridor -> hover Share -> disable Share & flush (evict_pending_hover) ->
    // continue diagonal across `other` inside Export's corridor -> Export stays open!
    surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export, InteractionEvent::PointerLeave, 140.0, 132.0, 50_000));
    b.push_pointer(ptr(share, InteractionEvent::PointerEnter, 155.0, 144.0, 55_000));
    surface.dispatch_events(b.as_validated());
    surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(other, InteractionEvent::PointerEnter, 175.0, 158.0, 65_000));
    b.push_pointer(ptr(other, InteractionEvent::PointerMove, 195.0, 170.0, 72_000));
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("cm-export-sub").is_some(),
        "P3-1: evicting disabled pending Share must NOT cancel Export's active corridor mid-diagonal"
    );
}
