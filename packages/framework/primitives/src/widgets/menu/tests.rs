use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

use super::*;

#[test]
fn standalone_menu_content_handles_leaf_and_submenu_keyboard_activation() {
    let leaf_hits = Rc::new(Cell::new(0u32));
    let sub_hits = Rc::new(Cell::new(0u32));
    let lh = Rc::clone(&leaf_hits);
    let sh = Rc::clone(&sub_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let lh = Rc::clone(&lh);
        let sh = Rc::clone(&sh);
        Root::builder()
            .default_open(true)
            .children(AnyView::new(
                Content::builder()
                    .test_id("standalone-menu")
                    .children(ChildrenFn::new(move || {
                        let lh2 = Rc::clone(&lh);
                        let sh2 = Rc::clone(&sh);
                        AnyView::new((
                            Item::builder()
                                .test_id("item-open")
                                .close_on_select(false)
                                .on_select(move |()| lh2.set(lh2.get() + 1))
                                .children(AnyView::new(Text("Open")))
                                .build(),
                            Sub::builder()
                                .id("sub-more")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("item-more")
                                        .children(AnyView::new(Text("More")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("sub-more-content")
                                        .children(ChildrenFn::new(move || {
                                            let sh3 = Rc::clone(&sh2);
                                            AnyView::new((
                                                Item::builder()
                                                    .test_id("item-export")
                                                    .on_select(move |()| sh3.set(sh3.get() + 1))
                                                    .children(AnyView::new(Text("Export")))
                                                    .build(),
                                                Sub::builder()
                                                    .id("sub-nested")
                                                    .children(AnyView::new((
                                                        SubTrigger::builder()
                                                            .test_id("item-nested")
                                                            .children(AnyView::new(Text("Nested")))
                                                            .build(),
                                                        SubContent::builder()
                                                            .test_id("sub-nested-content")
                                                            .children(ChildrenFn::new(|| {
                                                                AnyView::new(
                                                                    Item::builder()
                                                                        .test_id("item-deep")
                                                                        .children(AnyView::new(
                                                                            Text("Deep"),
                                                                        ))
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
                                .build(),
                        ))
                    }))
                    .build(),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let send_key = |surface: &mut ReactiveSurface, target_tid: &str, key: &str, ts: u64| {
        let target = surface.store().get_by_test_id(target_tid).unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: target,
            timestamp: TimestampUs(ts),
            key,
            code: key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        surface.dispatch_events(batch.as_validated());
    };

    // 1. Standalone leaf activates on Enter (even though Item sets PressActivationKeys::None).
    send_key(&mut surface, "item-open", "Enter", 1);
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        leaf_hits.get(),
        1,
        "standalone menu leaf activates on Enter"
    );

    // 2. Direct Focus on root SubTrigger (while item-open was active) updates roving so Enter
    // opens SubContent; direct Focus on nested SubTrigger inside SubContent lets Enter open
    // level 2; then Focus on item-export + Enter activates child leaf.
    let focus_on = |surface: &mut ReactiveSurface, target_tid: &str, ts: u64| {
        let target = surface.store().get_by_test_id(target_tid).unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_focus(SurfaceId::ROOT, target, TimestampUs(ts));
        surface.dispatch_events(batch.as_validated());
    };
    focus_on(&mut surface, "item-more", 2);
    send_key(&mut surface, "item-more", "Enter", 3);
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("sub-more-content")
            .is_some()
    );

    focus_on(&mut surface, "item-nested", 4);
    send_key(&mut surface, "item-nested", "Enter", 5);
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("sub-nested-content")
            .is_some()
    );

    // 3. Focusing sibling `item-export` while nested `sub-nested` is open closes `sub-nested`
    // so Enter activates `item-export` instead of `item-deep`!
    focus_on(&mut surface, "item-export", 6);
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("sub-nested-content")
            .is_none()
    );

    // 4. Focusing root sibling `item-open` while root `sub-more` is open closes `sub-more`
    // so Enter activates `item-open` instead of `item-export`!
    focus_on(&mut surface, "item-open", 7);
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("sub-more-content")
            .is_none()
    );
    send_key(&mut surface, "item-open", "Enter", 8);
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert_eq!(
        leaf_hits.get(),
        2,
        "Enter activates newly focused root sibling"
    );
    assert_eq!(
        sub_hits.get(),
        0,
        "closed submenu leaf must not steal Enter"
    );

    // 5. Reopen `sub-more` and activate `item-export` via Enter.
    focus_on(&mut surface, "item-more", 9);
    send_key(&mut surface, "item-more", "Enter", 10);
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("sub-more-content")
            .is_some()
    );
    send_key(&mut surface, "item-export", "Enter", 11);
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    assert_eq!(
        sub_hits.get(),
        1,
        "standalone submenu leaf activates on Enter"
    );
    assert!(surface.store().find_by_test_id("standalone-menu").is_none());
}

#[test]
fn disabling_active_menu_item_post_mount_updates_roving_tab_index_reactively() {
    let dis_slot = Rc::new(Cell::new(None));
    let dis_cap = Rc::clone(&dis_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let first_disabled = nativeview_reactive::Signal::new(false);
        dis_cap.set(Some(first_disabled));
        Root::builder()
            .default_open(true)
            .children(AnyView::new(
                Content::builder()
                    .test_id("dis-menu")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder()
                                .test_id("item-a")
                                .disabled(Prop::Derived(Box::new(move || first_disabled.get())))
                                .children(AnyView::new(Text("A")))
                                .build(),
                            Item::builder()
                                .test_id("item-b")
                                .children(AnyView::new(Text("B")))
                                .build(),
                        ))
                    }))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let a = surface.store().get_by_test_id("item-a").unwrap();
    let b = surface.store().get_by_test_id("item-b").unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(a)
            .unwrap()
            .tab_index(),
        Some(0)
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(b)
            .unwrap()
            .tab_index(),
        Some(-1)
    );

    let first_disabled = dis_slot.get().unwrap();
    surface.run_in_runtime(|| first_disabled.set(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(a)
            .unwrap()
            .tab_index(),
        Some(-1)
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(b)
            .unwrap()
            .tab_index(),
        Some(0)
    );
}

#[test]
fn disabling_open_submenu_trigger_closes_submenu_and_blocks_child_activation() {
    let dis_slot = Rc::new(Cell::new(None));
    let dis_cap = Rc::clone(&dis_slot);
    let child_hits = Rc::new(Cell::new(0u32));
    let ch = Rc::clone(&child_hits);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sub_disabled = nativeview_reactive::Signal::new(false);
        dis_cap.set(Some(sub_disabled));
        let ch = Rc::clone(&ch);
        Root::builder()
            .default_open(true)
            .children(AnyView::new(
                Content::builder()
                    .test_id("m-root")
                    .children(ChildrenFn::new(move || {
                        let ch2 = Rc::clone(&ch);
                        AnyView::new((
                            Sub::builder()
                                .id("sub-x")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("trig-x")
                                        .disabled(Prop::Derived(Box::new(move || {
                                            sub_disabled.get()
                                        })))
                                        .children(AnyView::new(Text("More")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("sub-x-content")
                                        .children(ChildrenFn::new(move || {
                                            let ch3 = Rc::clone(&ch2);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("child-x")
                                                    .on_select(move |()| ch3.set(ch3.get() + 1))
                                                    .children(AnyView::new(Text("Child")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Item::builder()
                                .test_id("leaf-y")
                                .children(AnyView::new(Text("Y")))
                                .build(),
                        ))
                    }))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let send_enter = |s: &mut ReactiveSurface, tid: &str, ts: u64| {
        let n = s.store().get_by_test_id(tid).unwrap();
        let mut b = EventBatchBuf::new();
        b.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: n,
            timestamp: TimestampUs(ts),
            key: "Enter",
            code: "Enter",
            flags: EventFlags::EMPTY,
            key_code: 13,
        });
        s.dispatch_events(b.as_validated());
    };
    send_enter(&mut surface, "trig-x", 1);
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub-x-content").is_some());
    // Reactively disable the open submenu's trigger -> closes submenu & blocks child activation!
    let sub_disabled = dis_slot.get().unwrap();
    surface.run_in_runtime(|| sub_disabled.set(true));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub-x-content").is_none());
    send_enter(&mut surface, "m-root", 2);
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(
        child_hits.get(),
        0,
        "disabled submenu child must never fire on Enter"
    );
}

#[cfg(feature = "overlays")]
#[test]
fn focus_transfer_and_keyboard_dispatch_cancel_pending_hover_corridor() {
    let rt = nativeview_reactive::ReactiveRuntime::new();
    rt.run(|| {
        let lvl = MenuLevel::new();
        let pending_opens = Rc::new(Cell::new(0u32));
        let po = Rc::clone(&pending_opens);
        *lvl.pending.borrow_mut() = Some(PendingSubHover {
            item_id: None,
            submenu_id: Some("sub-b".to_owned()),
            open_sub: Some(Callback::new(move |()| po.set(po.get() + 1))),
            is_disabled: None,
        });
        lvl.kbd.set_active_id("item-a");
        assert!(
            lvl.pending.borrow().is_none(),
            "focus transfer must cancel pending hover"
        );
        let _ = lvl.commit_pending.try_call(());
        assert_eq!(pending_opens.get(), 0);
        let po2 = Rc::clone(&pending_opens);
        *lvl.pending.borrow_mut() = Some(PendingSubHover {
            item_id: None,
            submenu_id: Some("sub-b".to_owned()),
            open_sub: Some(Callback::new(move |()| po2.set(po2.get() + 1))),
            is_disabled: None,
        });
        let _ = lvl
            .kbd
            .dispatch_root_content_key("ArrowDown", false, false, false);
        assert!(
            lvl.pending.borrow().is_none(),
            "keyboard dispatch must cancel pending hover"
        );
        let _ = lvl.commit_pending.try_call(());
        assert_eq!(pending_opens.get(), 0);
    });
}
