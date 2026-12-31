//! Pass 4 TDD regressions for `ContextMenu` same-batch un-flushed disable on `KeyDown` (P2-3)
//! and `open_key` root roving sync on explicit `SubTrigger` (P3-2).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyView, ChildrenFn, Prop, ReactiveSurface, Text};

use super::super::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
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
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts), InteractionEvent::PointerEnter, 10.0, 10.0)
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
) -> KeyOutcome {
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(node, key, *f + 1));
    s.dispatch_events(b.as_validated());
    let outcome = s.take_key_outcome();
    *f += 1;
    s.commit_to(FrameId(*f), h).unwrap();
    outcome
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

/// P2-3 + P3-2 regression:
/// 1. Same-batch un-flushed `share_dis.try_set(true)` before `KeyDown("ArrowRight" | "Enter" | " ", share)`
///    must NOT close an open sibling `export`, corrupt `open_sub`, move roving focus onto `share`,
///    or focus into `share` when `share` itself was already open.
/// 2. Opening a submenu via `open_key` on an explicit `SubTrigger` while roving is on another row
///    (`one`) must sync root roving onto that trigger so closing via `ArrowLeft` restores focus to
///    the opened trigger instead of stale `one`.
#[test]
fn context_menu_unflushed_disable_keydown_and_open_key_roving_sync() {
    let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let slot_view = Rc::clone(&share_dis_slot);
    let share_lvl_slot: Rc<RefCell<Option<MenuLevelContext>>> = Rc::default();
    let share_lvl_view = Rc::clone(&share_lvl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let share_dis = Signal::new(false);
        *slot_view.borrow_mut() = Some(share_dis);
        let share_lvl_cap = Rc::clone(&share_lvl_view);
        Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trig")
                    .children(AnyView::new(Text("Target")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder()
                                .test_id("one")
                                .children(AnyView::new(Text("One")))
                                .build(),
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("export")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("export-sub")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("export-pdf")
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
                                        .test_id("share")
                                        .disabled(Prop::Derived(Box::new(move || share_dis.get())))
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("share-sub")
                                        .children(ChildrenFn::new({
                                            let cap = Rc::clone(&share_lvl_cap);
                                            move || {
                                                *cap.borrow_mut() =
                                                    nativeview_reactive::try_use_context::<MenuLevelContext>();
                                                AnyView::new(
                                                    Item::builder()
                                                        .test_id("share-link")
                                                        .children(AnyView::new(Text("Link")))
                                                        .build(),
                                                )
                                            }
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
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    open_cm(&mut surface, &mut headless, &mut frame);

    let share_dis = share_dis_slot.borrow().unwrap();
    let one = surface.store().get_by_test_id("one").unwrap();
    let export = surface.store().get_by_test_id("export").unwrap();
    let share = surface.store().get_by_test_id("share").unwrap();

    // P3-2: hover `one` (roving = `one`), then press ArrowRight on explicit `export` -> opens
    // `export-sub` AND syncs root roving to `export` so ArrowLeft restores focus to `export`!
    hover_node(&mut surface, &mut headless, &mut frame, one);
    assert_eq!(
        send_key(&mut surface, &mut headless, &mut frame, export, "ArrowRight"),
        KeyOutcome::DefaultPrevented
    );
    assert!(surface.store().find_by_test_id("export-sub").is_some());

    let export_pdf = surface.store().get_by_test_id("export-pdf").unwrap();
    send_key(&mut surface, &mut headless, &mut frame, export_pdf, "ArrowLeft");
    assert!(surface.store().find_by_test_id("export-sub").is_none());
    assert!(
        surface.store().try_row::<Interaction>(export).unwrap().autofocus(),
        "P3-2: closing submenu opened via open_key must restore focus to `export`, not stale `one`"
    );
    assert!(
        !surface.store().try_row::<Interaction>(one).unwrap().autofocus(),
        "P3-2: stale `one` must not regain focus"
    );

    // P2-3 (sibling-open): open `export`, disable `share` WITHOUT flushing, then dispatch
    // ArrowRight / Enter / " " on `share` -> `export-sub` stays open & `share-sub` never opens!
    for key in ["ArrowRight", "Enter", " "] {
        surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        hover_node(&mut surface, &mut headless, &mut frame, export);
        assert!(surface.store().find_by_test_id("export-sub").is_some());

        // Disable `share` WITHOUT flushing, then send key to `share`.
        surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
        assert_eq!(
            send_key(&mut surface, &mut headless, &mut frame, share, key),
            KeyOutcome::DefaultPrevented
        );
        assert!(
            surface.store().find_by_test_id("export-sub").is_some(),
            "P2-3: un-flushed disabled `share` on {key:?} must NOT close open sibling `export`"
        );
        assert!(
            surface.store().find_by_test_id("share-sub").is_none(),
            "P2-3: un-flushed disabled `share` on {key:?} must NOT open `share-sub`"
        );
    }

    // P2-3 (self-open): hover-open `share` (focus stays on `share`), disable `share` WITHOUT
    // flushing, then send ArrowRight on `share` -> must NOT focus `share-link`!
    surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    hover_node(&mut surface, &mut headless, &mut frame, share);
    let share_lvl = share_lvl_slot.borrow().clone().unwrap();
    surface.run_in_runtime(|| assert!(!share_lvl.is_highlighted()));

    surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(share, "ArrowRight", frame + 31));
    surface.dispatch_events(b.as_validated());
    // Inspect synchronously BEFORE commit (same batch!): `share_lvl` must NOT have been focused!
    surface.run_in_runtime(|| {
        assert!(
            !share_lvl.is_highlighted(),
            "P2-3: un-flushed disabled self-open `share` must NOT focus `share-link`"
        );
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("share-sub").is_none());
}

/// P2-1 regression: `ArrowDown`/`ArrowUp`/`Home`/`End` in `FlushMode::Manual` must honor live
/// `MenuEntry::is_inactive` (both un-flushed disabled and hidden) so:
/// 1. 3-item menu `[one, two(disabled/hidden un-flushed), three]` skips `two` and lands on `three`
///    (and stays focused on `three` after flush instead of dropping to `content`).
/// 2. 2-item menu `[Sub("export") open, Sub("share" disabled un-flushed)]` keeps roving on
///    `export` and does NOT close `export`.
#[test]
fn context_menu_arrow_keys_respect_unflushed_live_inactive_items() {
    use nativeview_context_menu::MenuActionAttributes;
    use nativeview_reactive::LocalSignal;

    // Case A: 3-item menu — disable AND hide middle item `two` un-flushed before ArrowDown.
    for next_attr in [MenuActionAttributes::DISABLED, MenuActionAttributes::HIDDEN] {
        let two_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
        let slot_view = Rc::clone(&two_attr_slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let two_attr = LocalSignal::new(MenuActionAttributes::default());
            *slot_view.borrow_mut() = Some(two_attr);
            Root::builder()
                .presentation(PresentationPolicy::custom())
                .children(AnyView::new((
                    Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("Target"))).build(),
                    Content::builder()
                        .test_id("cm-content")
                        .children(ChildrenFn::new(move || {
                            AnyView::new((
                                Item::builder().test_id("one").children(AnyView::new(Text("One"))).build(),
                                Item::builder()
                                    .test_id("two")
                                    .attributes(Prop::Derived(Box::new(move || two_attr.get())))
                                    .children(AnyView::new(Text("Two")))
                                    .build(),
                                Item::builder().test_id("three").children(AnyView::new(Text("Three"))).build(),
                            ))
                        }))
                        .build(),
                )))
                .build()
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        open_cm(&mut surface, &mut headless, &mut frame);

        let content = surface.store().get_by_test_id("cm-content").unwrap();
        let one = surface.store().get_by_test_id("one").unwrap();
        let three = surface.store().get_by_test_id("three").unwrap();
        send_key(&mut surface, &mut headless, &mut frame, content, "ArrowDown");
        assert!(surface.store().try_row::<Interaction>(one).unwrap().autofocus());

        // Mark `two` disabled/hidden WITHOUT flushing, then press ArrowDown.
        let two_attr = two_attr_slot.borrow().unwrap();
        surface.run_in_runtime(|| { let _ = two_attr.try_set(next_attr); });
        send_key(&mut surface, &mut headless, &mut frame, one, "ArrowDown");
        assert!(
            surface.store().try_row::<Interaction>(three).unwrap().autofocus(),
            "P2-1 ({next_attr:?}): ArrowDown must skip un-flushed inactive `two` and land on `three`"
        );
    }

    // Case B: 2-item menu `[export (open), share (disabled un-flushed)]` -> ArrowDown keeps export open!
    let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let slot_view = Rc::clone(&share_dis_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let share_dis = Signal::new(false);
        *slot_view.borrow_mut() = Some(share_dis);
        Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                Trigger::builder().test_id("cm-trig").children(AnyView::new(Text("Target"))).build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id("export").children(AnyView::new(Text("Export"))).build(),
                                    SubContent::builder()
                                        .test_id("export-sub")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(Item::builder().test_id("pdf").children(AnyView::new(Text("PDF"))).build())
                                        }))
                                        .build(),
                                )))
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
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(Item::builder().test_id("link").children(AnyView::new(Text("Link"))).build())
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
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    open_cm(&mut surface, &mut headless, &mut frame);

    let export = surface.store().get_by_test_id("export").unwrap();
    hover_node(&mut surface, &mut headless, &mut frame, export);
    assert!(surface.store().find_by_test_id("export-sub").is_some());

    let share_dis = share_dis_slot.borrow().unwrap();
    surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    send_key(&mut surface, &mut headless, &mut frame, export, "ArrowDown");
    assert!(
        surface.store().find_by_test_id("export-sub").is_some(),
        "P2-1: ArrowDown with only other sibling un-flushed disabled must NOT close open `export`"
    );
    assert!(surface.store().try_row::<Interaction>(export).unwrap().autofocus());
}

/// Under `FlushMode::Auto`, synchronous effects triggered by closing or switching a child submenu
/// can re-enter `MenuLevelContext` (`update_item_flags` -> `close_open_sub`). No `active_sub_level`
/// `Ref`/`RefMut` guard may stay alive across those calls.
#[test]
fn flush_mode_auto_reentrant_active_sub_level_never_double_borrows() {
    use std::cell::Cell;
    use nativeview_reactive::{Callback, FlushMode, ReactiveRuntime, create_effect};
    use super::MenuEntry;
    #[cfg(feature = "overlays")]
    use super::super::corridor::PendingHover;

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let root = MenuLevelContext::new(None, None);
        let child = MenuLevelContext::new(Some(&root), None);
        let grand = MenuLevelContext::new(Some(&child), None);
        let reenter_armed = Rc::new(Cell::new(false));
        let reenter_hits = Rc::new(Cell::new(0u32));

        let child_open_cb = {
            let root_c = root.clone();
            let child_c = child.clone();
            Callback::new(move |()| {
                let _ = root_c
                    .active_sub_level
                    .borrow_mut()
                    .replace(("sub1".to_owned(), child_c.clone()));
            })
        };
        root.register_item(MenuEntry {
            id: "more".to_owned(),
            disabled: false,
            hidden: false,
            is_inactive: None,
            on_activate: Callback::new(|()| {}),
            submenu_id: Some("sub1".to_owned()),
            open_submenu: Some(child_open_cb),
        });
        root.register_item(MenuEntry {
            id: "leaf".to_owned(),
            disabled: false,
            hidden: false,
            is_inactive: None,
            on_activate: Callback::new(|()| {}),
            submenu_id: None,
            open_submenu: None,
        });

        let root_eff = root.clone();
        let child_eff = child.clone();
        let armed_eff = Rc::clone(&reenter_armed);
        let hits_eff = Rc::clone(&reenter_hits);
        create_effect(move || {
            let sub2 = child_eff.open_sub.get();
            if sub2.is_none() && armed_eff.replace(false) {
                hits_eff.set(hits_eff.get() + 1);
                root_eff.update_item_flags("more", true, false);
            }
        });

        let seed = || {
            root.update_item_flags("more", false, false);
            let _ = root.open_sub.try_set(Some("sub1".to_owned()));
            *root.active_sub_level.borrow_mut() = Some(("sub1".to_owned(), child.clone()));
            let _ = child.open_sub.try_set(Some("sub2".to_owned()));
            *child.active_sub_level.borrow_mut() = Some(("sub2".to_owned(), grand.clone()));
            reenter_armed.set(true);
        };

        seed();
        root.close_open_sub();

        seed();
        assert!(root.open_submenu_for("more"));

        #[cfg(feature = "overlays")]
        {
            use crate::hover_corridor::PointerSample;
            seed();
            root.commit_hover(PendingHover {
                item_id: "more".to_owned(),
                submenu_id: Some("sub1".to_owned()),
                open_sub_on_hover: Some(child_open_cb),
                is_inactive: None,
            });

            seed();
            root.handle_item_pointer_enter(
                PointerSample::mouse(10.0, 10.0, 1),
                PendingHover {
                    item_id: "more".to_owned(),
                    submenu_id: Some("sub1".to_owned()),
                    open_sub_on_hover: Some(child_open_cb),
                    is_inactive: None,
                },
            );

            seed();
            *root.pending_hover.borrow_mut() = Some(PendingHover {
                item_id: "leaf".to_owned(),
                submenu_id: None,
                open_sub_on_hover: None,
                is_inactive: None,
            });
            let _ = root.commit_pending.try_call(());
        }

        assert!(reenter_hits.get() >= 2, "synchronous re-entrant effect must have fired");
    });
}

/// P1-1 + P3-1: same-batch revert never poisons roving, live re-enable/unhide works before flush,
/// and `is_inactive == None` never spuriously writes `roving`.
#[test]
fn context_menu_live_revert_reenable_unhide_and_zero_spurious_roving_writes() {
    use std::cell::Cell;
    use nativeview_context_menu::MenuActionAttributes;
    use nativeview_reactive::{Callback, FlushMode, LocalSignal, ReactiveRuntime, create_effect};
    use super::MenuEntry;

    // (c) P3-1: zero spurious roving writes when `is_inactive == None` on disabled/hidden entries.
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let root = MenuLevelContext::new(None, None);
        for (id, disabled, hidden) in [("a", false, false), ("b", true, false), ("c", false, true)] {
            root.register_item(MenuEntry {
                id: id.to_owned(), disabled, hidden, is_inactive: None,
                on_activate: Callback::new(|()| {}), submenu_id: None, open_submenu: None,
            });
        }
        let writes = Rc::new(Cell::new(0u32));
        let (w_eff, r_eff) = (Rc::clone(&writes), root.clone());
        create_effect(move || {
            let _ = r_eff.roving.try_with(|r| r.items().len());
            w_eff.set(w_eff.get() + 1);
        });
        assert_eq!(writes.get(), 1);
        root.sync_roving_live();
        root.sync_roving_live();
        assert_eq!(writes.get(), 1, "P3-1: sync_roving_live must not spuriously write roving");
    });

    // (a) & (b): test both DISABLED and HIDDEN transitions in Manual mode.
    for inactive_attr in [MenuActionAttributes::DISABLED, MenuActionAttributes::HIDDEN] {
        let two_hits = Rc::new(Cell::new(0u32));
        let two_hits_view = Rc::clone(&two_hits);
        let two_attr_slot: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> = Rc::default();
        let two_slot_view = Rc::clone(&two_attr_slot);
        let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
        let share_slot_view = Rc::clone(&share_dis_slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let two_attr = LocalSignal::new(MenuActionAttributes::default());
            *two_slot_view.borrow_mut() = Some(two_attr);
            let share_dis = Signal::new(true);
            *share_slot_view.borrow_mut() = Some(share_dis);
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
                                Item::builder().test_id("one").children(AnyView::new(Text("1"))).build(),
                                Item::builder()
                                    .test_id("two")
                                    .attributes(Prop::Derived(Box::new(move || two_attr.get())))
                                    .on_select(move |()| th2.set(th2.get() + 1))
                                    .children(AnyView::new(Text("2")))
                                    .build(),
                                Item::builder().test_id("three").children(AnyView::new(Text("3"))).build(),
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
                                            .children(ChildrenFn::new(|| {
                                                AnyView::new(Item::builder().test_id("link").children(AnyView::new(Text("L"))).build())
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
        surface.commit_to(FrameId(f), &mut h).unwrap();
        open_cm(&mut surface, &mut h, &mut f);

        let content = surface.store().get_by_test_id("cm-content").unwrap();
        let one = surface.store().get_by_test_id("one").unwrap();
        let two = surface.store().get_by_test_id("two").unwrap();
        let three = surface.store().get_by_test_id("three").unwrap();
        let two_attr = two_attr_slot.borrow().unwrap();
        let share_dis = share_dis_slot.borrow().unwrap();
        send_key(&mut surface, &mut h, &mut f, content, "ArrowDown");

        // (a1) Same-batch revert BEFORE flush: enabled -> inactive -> ArrowDown -> revert -> ArrowUp lands on `two`.
        surface.run_in_runtime(|| { let _ = two_attr.try_set(inactive_attr); });
        let mut b = EventBatchBuf::new();
        b.push_key(InteractionEvent::KeyDown, key_ev(one, "ArrowDown", 3));
        surface.dispatch_events(b.as_validated());
        surface.run_in_runtime(|| { let _ = two_attr.try_set(MenuActionAttributes::default()); });
        send_key(&mut surface, &mut h, &mut f, three, "ArrowUp");
        assert!(surface.store().try_row::<Interaction>(two).unwrap().autofocus(), "P1-1a: pre-flush ArrowUp lands on reverted `two`");

        // (a2) Same-batch revert followed directly by flush: hover + ArrowUp work AFTER flush too!
        send_key(&mut surface, &mut h, &mut f, two, "ArrowUp");
        surface.run_in_runtime(|| { let _ = two_attr.try_set(inactive_attr); });
        let mut b = EventBatchBuf::new();
        b.push_key(InteractionEvent::KeyDown, key_ev(one, "ArrowDown", 4));
        surface.dispatch_events(b.as_validated());
        surface.run_in_runtime(|| { let _ = two_attr.try_set(MenuActionAttributes::default()); });
        f += 1;
        surface.commit_to(FrameId(f), &mut h).unwrap();
        assert!(surface.store().try_row::<Interaction>(three).unwrap().autofocus());

        hover_node(&mut surface, &mut h, &mut f, two);
        assert!(surface.store().try_row::<Interaction>(two).unwrap().autofocus(), "P1-1a: hover `two` works after revert+flush");
        send_key(&mut surface, &mut h, &mut f, two, "ArrowDown");
        send_key(&mut surface, &mut h, &mut f, three, "ArrowUp");
        assert!(surface.store().try_row::<Interaction>(two).unwrap().autofocus(), "P1-1a: ArrowUp lands on reverted `two` after flush");

        // (b) Flushed inactive `two` & disabled `share` -> same-batch live re-enable/unhide before flush!
        surface.run_in_runtime(|| { let _ = two_attr.try_set(inactive_attr); });
        f += 1;
        surface.commit_to(FrameId(f), &mut h).unwrap();
        hover_node(&mut surface, &mut h, &mut f, one);

        surface.run_in_runtime(|| {
            let _ = two_attr.try_set(MenuActionAttributes::default());
            let _ = share_dis.try_set(false);
        });
        let mut b = EventBatchBuf::new();
        b.push_key(InteractionEvent::KeyDown, key_ev(one, "ArrowDown", 8));
        b.push_key(InteractionEvent::KeyDown, key_ev(content, "Enter", 9));
        surface.dispatch_events(b.as_validated());
        assert_eq!(two_hits.get(), 1, "P1-1b ({inactive_attr:?}): same-batch live re-enabled `two` must navigate & activate");

        f += 1;
        surface.commit_to(FrameId(f), &mut h).unwrap();
        surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
        open_cm(&mut surface, &mut h, &mut f);
        let content = surface.store().get_by_test_id("cm-content").unwrap();
        surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
        let mut b = EventBatchBuf::new();
        b.push_key(InteractionEvent::KeyDown, key_ev(content, "End", 11));
        b.push_key(InteractionEvent::KeyDown, key_ev(content, "ArrowRight", 12));
        surface.dispatch_events(b.as_validated());
        f += 1;
        surface.commit_to(FrameId(f), &mut h).unwrap();
        assert!(surface.store().find_by_test_id("share-sub").is_some(), "P1-1b: same-batch re-enabled `share` opens via End+ArrowRight");
    }
}
