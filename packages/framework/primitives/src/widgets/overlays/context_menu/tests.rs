//! Unit and headless runtime tests for `context_menu` across both `Native` (`nv.context_menu`)
//! and `Custom` (`OverlayLayer::Menu` + roving focus + submenus) presentation modes.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_context_menu::{
    read_context_menu_deferred, read_context_menu_spec, ContextMenu as ContextMenuTable,
    ContextMenuEventBufExt, ContextMenuItem, ContextMenuSpec, MenuAction, MenuActionAttributes,
    MenuItemState, PreviewCommitStyle, PreviewConfig,
};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, Layout, Overlay, OverlayLayer};
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

use crate::presentation::PresentationPolicy;

use super::*;

#[test]
fn canonical_context_menu_types_reexported_from_module() {
    let attrs = MenuActionAttributes::DESTRUCTIVE | MenuActionAttributes::KEEPS_MENU_PRESENTED;
    assert!(attrs.is_destructive());
    assert!(attrs.keeps_menu_presented());
    assert!(!attrs.is_disabled());

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Reply")
            .icon("arrowshape.turn.up.left")
            .state(MenuItemState::Off)
            .into(),
        ContextMenuItem::Deferred { deferred_id: 42 },
    ])
    .title("Message")
    .preview(
        PreviewConfig::default()
            .border_radius(12.0)
            .commit_style(PreviewCommitStyle::Pop),
    );
    assert_eq!(spec.items.len(), 2);
}

#[test]
fn native_mode_attaches_nv_context_menu_events_and_live_deferred_resolution() {
    let actions: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(Vec::new()));
    let lifecycle: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let deferred_reqs: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(Vec::new()));
    let open_log: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));

    let actions_cb = Rc::clone(&actions);
    let lc_wo = Rc::clone(&lifecycle);
    let lc_do = Rc::clone(&lifecycle);
    let lc_wc = Rc::clone(&lifecycle);
    let lc_dc = Rc::clone(&lifecycle);
    let lc_pc = Rc::clone(&lifecycle);
    let def_cb = Rc::clone(&deferred_reqs);
    let open_cb = Rc::clone(&open_log);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let def_state = LocalSignal::new(DeferredState::Idle);
        let resolved_items = LocalSignal::new(Option::<Vec<ContextMenuItem>>::None);
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Copy").into(),
            ContextMenuItem::Deferred { deferred_id: 77 },
            MenuAction::new(2, "Delete").destructive().into(),
        ])
        .title("File");

        let actions_cb = Rc::clone(&actions_cb);
        let lc_wo = Rc::clone(&lc_wo);
        let lc_do = Rc::clone(&lc_do);
        let lc_wc = Rc::clone(&lc_wc);
        let lc_dc = Rc::clone(&lc_dc);
        let lc_pc = Rc::clone(&lc_pc);
        let def_cb = Rc::clone(&def_cb);
        let open_cb = Rc::clone(&open_cb);

        Root::builder()
            .presentation(PresentationPolicy::NATIVE)
            .spec(spec)
            .accessibility_label("File actions")
            .on_open_change(move |v: bool| open_cb.borrow_mut().push(v))
            .on_action(move |id: u32| actions_cb.borrow_mut().push(id))
            .on_will_open(move |()| lc_wo.borrow_mut().push("will_open"))
            .on_did_open(move |()| lc_do.borrow_mut().push("did_open"))
            .on_will_close(move |()| lc_wc.borrow_mut().push("will_close"))
            .on_did_close(move |()| lc_dc.borrow_mut().push("did_close"))
            .on_preview_press(move |()| lc_pc.borrow_mut().push("preview_commit"))
            .on_deferred_request(move |id: u32| def_cb.borrow_mut().push(id))
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("native-trigger")
                    .children(AnyView::new(Text("Card")))
                    .build(),
                Preview::builder()
                    .children(ChildrenFn::new(|| AnyView::new(Text("Custom Preview"))))
                    .build(),
                AuxiliaryPreview::builder()
                    .children(ChildrenFn::new(|| AnyView::new(Text("Reactions"))))
                    .build(),
                Deferred::builder()
                    .deferred_id(77)
                    .state(def_state)
                    .resolved_items(resolved_items)
                    .on_request(move |()| {
                        def_state.set(DeferredState::Ready);
                        resolved_items.set(Some(vec![MenuAction::new(78, "Translate").into()]));
                    })
                    .loading(ChildrenFn::new(|| AnyView::new(Text("Loading..."))))
                    .children(ChildrenFn::new(|| AnyView::new(Text("Ready"))))
                    .build(),
                Content::builder()
                    .test_id("should-not-mount-in-native")
                    .children(ChildrenFn::new(|| AnyView::new(Text("Custom"))))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let trigger = surface
        .store()
        .find_by_test_id("native-trigger")
        .expect("native trigger");
    let row = surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .expect("nv.context_menu row attached");
    assert_eq!(row.label(), "File actions");
    let spec_view = read_context_menu_spec(surface.store(), row.spec()).expect("spec resource");
    assert_eq!(spec_view.title(), "File");
    assert_eq!(spec_view.items().len(), 3);
    assert!(
        spec_view.preview().and_then(|p| p.custom_node_id).is_some(),
        "Preview node_ref must populate spec.preview.custom_node_id"
    );
    assert!(
        spec_view.auxiliary_preview_node_id().is_some(),
        "AuxiliaryPreview node_ref must populate spec.auxiliary_preview_node_id"
    );

    let mut batch = EventBatchBuf::new();
    batch.push_context_menu_will_open(SurfaceId::ROOT, trigger, TimestampUs(1));
    batch.push_context_menu_did_open(SurfaceId::ROOT, trigger, TimestampUs(2));
    batch.push_context_menu_deferred_request(SurfaceId::ROOT, trigger, TimestampUs(3), 77);
    batch.push_context_menu_action(SurfaceId::ROOT, trigger, TimestampUs(4), 2);
    batch.push_context_menu_preview_commit(SurfaceId::ROOT, trigger, TimestampUs(5));
    batch.push_context_menu_will_close(SurfaceId::ROOT, trigger, TimestampUs(6));
    batch.push_context_menu_did_close(SurfaceId::ROOT, trigger, TimestampUs(7));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(*actions.borrow(), vec![2]);
    assert_eq!(*deferred_reqs.borrow(), vec![77]);
    assert_eq!(*open_log.borrow(), vec![true, false]);
    assert_eq!(
        *lifecycle.borrow(),
        vec![
            "will_open",
            "did_open",
            "preview_commit",
            "will_close",
            "did_close"
        ]
    );
    assert!(
        surface
            .store()
            .find_by_test_id("should-not-mount-in-native")
            .is_none(),
        "Custom overlay Content must not mount in Native mode"
    );

    // Deferred handler resolved id=77 into nv.res.context_menu_deferred on the trigger row!
    let updated_row = surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .expect("updated row");
    let def_view = read_context_menu_deferred(surface.store(), updated_row.deferred_resolution())
        .expect("nv.res.context_menu_deferred populated");
    assert_eq!(def_view.entry_count(), 1);
    let resolved = def_view.find(77).expect("deferred 77");
    assert_eq!(resolved.len(), 1);
}

#[test]
fn custom_mode_supports_pointer_anchoring_roving_focus_submenus_hidden_destructive_and_checkbox() {
    let picked: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let picked_a = Rc::clone(&picked);
    let picked_cb = Rc::clone(&picked);
    let picked_sub = Rc::clone(&picked);
    let picked_del = Rc::clone(&picked);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let checked = LocalSignal::new(MenuItemState::Off);
        let picked_a = Rc::clone(&picked_a);
        let picked_cb = Rc::clone(&picked_cb);
        let picked_sub = Rc::clone(&picked_sub);
        let picked_del = Rc::clone(&picked_del);

        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trigger")
                    .children(AnyView::new(Text("Target")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        let picked_a = Rc::clone(&picked_a);
                        let picked_cb = Rc::clone(&picked_cb);
                        let picked_sub = Rc::clone(&picked_sub);
                        let picked_del = Rc::clone(&picked_del);
                        AnyView::new((
                            Item::builder()
                                .test_id("item-open")
                                .on_select(move |()| picked_a.borrow_mut().push("open"))
                                .children(AnyView::new(Text("Open")))
                                .build(),
                            Item::builder()
                                .test_id("item-hidden")
                                .attributes(MenuActionAttributes::HIDDEN)
                                .children(AnyView::new(Text("Secret")))
                                .build(),
                            Item::builder()
                                .test_id("item-disabled")
                                .attributes(MenuActionAttributes::DISABLED)
                                .children(AnyView::new(Text("Locked")))
                                .build(),
                            CheckboxItem::builder()
                                .test_id("item-check")
                                .state(checked)
                                .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
                                .on_select(move |()| {
                                    checked.set(MenuItemState::On);
                                    picked_cb.borrow_mut().push("check");
                                })
                                .children(AnyView::new(Text("Pin")))
                                .build(),
                            Sub::builder()
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("sub-trigger")
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("sub-content")
                                        .children(ChildrenFn::new(move || {
                                            let picked_sub = Rc::clone(&picked_sub);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("sub-copy")
                                                    .on_select(move |()| {
                                                        picked_sub.borrow_mut().push("copy_link")
                                                    })
                                                    .children(AnyView::new(Text("Copy Link")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Separator::builder().build(),
                            Item::builder()
                                .test_id("item-delete")
                                .attributes(MenuActionAttributes::DESTRUCTIVE)
                                .on_select(move |()| picked_del.borrow_mut().push("delete"))
                                .children(AnyView::new(Text("Delete")))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Open at pointer (128, 74).
    let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(10), 128.0, 74.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let content = surface.store().find_by_test_id("cm-content").unwrap();
    let ov = surface.store().try_row::<Overlay>(content).expect("Overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Menu);
    let lay = surface.store().try_row::<Layout>(content).expect("Layout row");
    assert!((lay.inset_left().value() - 128.0).abs() < 0.5);
    assert!((lay.inset_top().value() - 74.0).abs() < 0.5);

    // HIDDEN item must not mount.
    assert!(surface.store().find_by_test_id("item-hidden").is_none());

    // CheckboxItem starts unchecked (`aria-checked="false"`).
    let chk = surface.store().find_by_test_id("item-check").unwrap();
    let chk_a11y = surface.store().try_row::<Accessibility>(chk).unwrap();
    assert_eq!(chk_a11y.role(), Some(AriaRole::MenuItem));
    assert_eq!(chk_a11y.checked(), Some(AriaTriState::False));

    // Destructive item emits `data-destructive="true"` under `web-html`.
    #[cfg(feature = "web-html")]
    {
        use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
        let del = surface.store().find_by_test_id("item-delete").unwrap();
        let res = surface.store().try_row::<HtmlDataAttrs>(del).unwrap().entries();
        let list = surface.store().resource::<DataAttrList>(res).unwrap();
        assert!(list.iter().any(|(k, v)| k == "destructive" && v == "true"));
    }

    // Roving ArrowDown skips disabled item -> lands on CheckboxItem -> Enter checks & keeps open!
    let mut keys = EventBatchBuf::new();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(20),
        key: "ArrowDown",
        code: "ArrowDown",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(21),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(*picked.borrow(), vec!["check"]);
    assert!(
        surface.store().find_by_test_id("cm-content").is_some(),
        "KEEPS_MENU_PRESENTED must keep menu open"
    );
    let chk_after = surface.store().try_row::<Accessibility>(chk).unwrap();
    assert_eq!(chk_after.checked(), Some(AriaTriState::True));

    // ArrowDown -> SubTrigger -> ArrowRight opens SubContent -> ArrowLeft closes it!
    keys.clear();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(30),
        key: "ArrowDown",
        code: "ArrowDown",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(31),
        key: "ArrowRight",
        code: "ArrowRight",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    let sub_content = surface
        .store()
        .find_by_test_id("sub-content")
        .expect("ArrowRight must open SubContent");

    keys.clear();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: sub_content,
        timestamp: TimestampUs(32),
        key: "ArrowLeft",
        code: "ArrowLeft",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("sub-content").is_none(),
        "ArrowLeft must close SubContent"
    );

    // Pointer hover on SubTrigger opens SubContent; hovering a sibling closes it.
    let sub_trigger = surface.store().find_by_test_id("sub-trigger").unwrap();
    let open_item = surface.store().find_by_test_id("item-open").unwrap();
    let mut hover = EventBatchBuf::new();
    hover.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: sub_trigger,
        timestamp: TimestampUs(35),
        event: nativeview_abi::InteractionEvent::PointerEnter,
        x: 0.0,
        y: 0.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: 0,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(hover.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("sub-content").is_some(),
        "PointerEnter on SubTrigger must open SubContent"
    );

    hover.clear();
    hover.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: open_item,
        timestamp: TimestampUs(36),
        event: nativeview_abi::InteractionEvent::PointerEnter,
        x: 0.0,
        y: 0.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: 0,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(hover.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("sub-content").is_none(),
        "PointerEnter on sibling item must close SubContent"
    );

    // End jumps to last item (Delete); Home jumps back to Open; Escape closes the menu.
    keys.clear();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(40),
        key: "End",
        code: "End",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(41),
        key: "Home",
        code: "Home",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(42),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("cm-content").is_none(),
        "Escape must close Content"
    );
}
