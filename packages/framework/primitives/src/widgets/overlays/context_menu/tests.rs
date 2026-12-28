//! Unit and headless runtime tests for `context_menu` across both `Native` (`nv.context_menu`)
//! and `Custom` (`OverlayLayer::Menu` + Web `popover="auto"` + roving focus + submenus) modes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    ContextMenu as ContextMenuTable, ContextMenuDeferred, ContextMenuEventBufExt, ContextMenuItem,
    ContextMenuSpec, MenuAction, MenuActionAttributes, MenuElementSize, MenuItemState,
    PreviewCommitStyle, PreviewConfig, PreviewSize, read_context_menu_deferred,
    read_context_menu_spec,
};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AriaTriState, DebugId, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    PointerEvents, Position, Visual,
};
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, ReactiveSurface, Show, Text, TypedEventModifier,
};

use nativeview_interop::traits::{RealizedTables, TraitOverrides};
use nativeview_store::NvTable;
use nativeview_view::TraitScope;

use crate::focus::FocusScope;
use crate::presentation::PresentationPolicy;

use super::*;

/// A host that presents `nv.context_menu` natively.
fn host_menu_presenter() -> RealizedTables {
    RealizedTables::from_keys([ContextMenuTable::DESC.key.0])
}

#[test]
fn canonical_context_menu_types_and_preview_hook_fallback() {
    let attrs = MenuActionAttributes::DESTRUCTIVE | MenuActionAttributes::KEEPS_MENU_PRESENTED;
    assert!(attrs.is_destructive());
    assert!(attrs.keeps_menu_presented());
    assert!(!attrs.is_disabled());

    let seen_preview: Rc<RefCell<Option<PreviewConfig>>> = Rc::new(RefCell::new(None));
    let seen_cb = Rc::clone(&seen_preview);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let seen_cb = Rc::clone(&seen_cb);
        let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Reply").into()])
            .title("Message")
            .preview(
                PreviewConfig::default()
                    .border_radius(14.0)
                    .commit_style(PreviewCommitStyle::Pop),
            );
        Root::builder()
            .spec(spec)
            .children(AnyView::new(Show::new(true, move || {
                *seen_cb.borrow_mut() = Some(use_context_menu_preview_config());
                Text("ok")
            })))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let pv = seen_preview.borrow().expect("preview fallback from spec");
    assert_eq!(pv.border_radius, 14.0);
    assert_eq!(pv.commit_style, PreviewCommitStyle::Pop);
}

#[test]
fn native_mode_attaches_nv_context_menu_offscreen_previews_and_monotonic_deferred() {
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
        // Seed deferred_prop with revision = 5 to verify local resolutions strictly exceed it.
        let base_deferred = ContextMenuDeferred::new(5, Vec::new());

        let actions_cb = Rc::clone(&actions_cb);
        let lc_wo = Rc::clone(&lc_wo);
        let lc_do = Rc::clone(&lc_do);
        let lc_wc = Rc::clone(&lc_wc);
        let lc_dc = Rc::clone(&lc_dc);
        let lc_pc = Rc::clone(&lc_pc);
        let def_cb = Rc::clone(&def_cb);
        let open_cb = Rc::clone(&open_cb);

        let dismiss_cb_cell: Rc<RefCell<Option<nativeview_reactive::Callback<()>>>> =
            Rc::new(RefCell::new(None));
        let dismiss_cb_inner = Rc::clone(&dismiss_cb_cell);

        let menu = Root::builder()
            .presentation(PresentationPolicy::NATIVE)
            .spec(spec)
            .deferred(base_deferred)
            .preferred_element_size(MenuElementSize::Medium)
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
                    .background_color(0xFF1E_293B)
                    .size_mode(PreviewSize::Stretch)
                    .children(ChildrenFn::new(|| AnyView::new(Text("Custom Preview"))))
                    .build(),
                Accessory::builder()
                    .location(AccessoryLocation::Preview)
                    .edge(AccessoryEdge::Auto)
                    .alignment(AccessoryAlignment::StretchTarget)
                    .offset_y(-12.0)
                    .transition(AccessoryTransition::Slide)
                    .transition_delay_ms(90)
                    .children(ChildrenFn::new(move || {
                        *dismiss_cb_inner.borrow_mut() = Some(use_context_menu_dismiss());
                        AnyView::new(Text("Reactions"))
                    }))
                    .build(),
                Accessory::builder()
                    .location(AccessoryLocation::Menu)
                    .edge(AccessoryEdge::Bottom)
                    .alignment(AccessoryAlignment::StretchScreen)
                    .offset_y(8.0)
                    .interactive(false)
                    .transition(AccessoryTransition::Fade)
                    .transition_delay_ms(160)
                    .children(ChildrenFn::new(|| AnyView::new(Text("Hint"))))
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
            .build();
        // The host declares its `nv.context_menu` presenter (AppKit/UIKit, Compose, ...).
        let _ = dismiss_cb_cell;
        TraitScope::new(
            TraitOverrides::new().with::<RealizedTables>(host_menu_presenter()),
            menu,
        )
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let trigger = surface.store().find_by_test_id("native-trigger").unwrap();
    let row = surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .expect("nv.context_menu row attached");
    assert_eq!(row.label(), "File actions");
    assert_eq!(row.dismiss_revision(), 0);
    let spec_view = read_context_menu_spec(surface.store(), row.spec()).unwrap();
    assert_eq!(spec_view.title(), "File");
    assert_eq!(spec_view.preferred_element_size(), MenuElementSize::Medium);
    assert_eq!(spec_view.items().len(), 3);

    // P0 #3: Preview & Accessories stay laid out off-screen (NOT Display::None) so native
    // snapshot/hosting APIs see non-zero bounds, invisible opacity, and pointer_events: None.
    let pv_cfg = spec_view.preview().unwrap();
    assert_eq!(pv_cfg.background_color, Some(0xFF1E_293B));
    assert_eq!(pv_cfg.size_mode, PreviewSize::Stretch);
    let pv_node = pv_cfg.custom_node_id.unwrap();
    let accessories = spec_view.accessories();
    assert_eq!(accessories.len(), 2);
    let acc0 = accessories.get(0).unwrap();
    assert_eq!(acc0.location, AccessoryLocation::Preview);
    assert_eq!(acc0.edge, AccessoryEdge::Auto);
    assert_eq!(acc0.alignment, AccessoryAlignment::StretchTarget);
    assert_eq!(acc0.offset_y, -12.0);
    assert!(acc0.interactive);
    assert_eq!(acc0.transition, AccessoryTransition::Slide);
    assert_eq!(acc0.transition_delay_ms, nativeview_context_menu::AccessoryDelayMs(90));
    let acc1 = accessories.get(1).unwrap();
    assert_eq!(acc1.location, AccessoryLocation::Menu);
    assert_eq!(acc1.edge, AccessoryEdge::Bottom);
    assert_eq!(acc1.alignment, AccessoryAlignment::StretchScreen);
    assert_eq!(acc1.offset_y, 8.0);
    assert!(!acc1.interactive);
    assert_eq!(acc1.transition, AccessoryTransition::Fade);
    assert_eq!(acc1.transition_delay_ms, nativeview_context_menu::AccessoryDelayMs(160));
    for (name, nid) in [
        ("preview", pv_node),
        ("acc0", acc0.node_id),
        ("acc1", acc1.node_id),
    ] {
        let lay = surface.store().try_row::<Layout>(nid).expect(name);
        assert_eq!(
            lay.position(),
            Position::Absolute,
            "{name} must be absolute"
        );
        assert!(
            lay.inset_left().value() <= -9_999.0,
            "{name} must be off-screen"
        );
        let vis = surface.store().try_row::<Visual>(nid).expect(name);
        assert_eq!(vis.opacity(), 0.0, "{name} must have opacity 0");
        let inter = surface.store().try_row::<Interaction>(nid).expect(name);
        assert_eq!(inter.pointer_events(), Some(PointerEvents::None));
    }

    // P1 #1: Deferred must NOT mount a phantom `context-menu-deferred` node in Native mode.
    let has_phantom_deferred = surface.store().live_nodes().any(|n| {
        surface
            .store()
            .try_row::<DebugId>(n)
            .is_some_and(|d| d.slot() == "context-menu-deferred")
    });
    assert!(
        !has_phantom_deferred,
        "Native mode must not mount phantom deferred node"
    );

    let mut batch = EventBatchBuf::new();
    batch.push_context_menu_will_open(SurfaceId::ROOT, trigger, TimestampUs(1));
    batch.push_context_menu_did_open(SurfaceId::ROOT, trigger, TimestampUs(2));
    batch.push_context_menu_deferred_request(SurfaceId::ROOT, trigger, TimestampUs(3), 77);
    batch.push_context_menu_action(SurfaceId::ROOT, trigger, TimestampUs(4), 2);
    batch.push_context_menu_preview_commit(SurfaceId::ROOT, trigger, TimestampUs(5));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(*actions.borrow(), vec![2]);
    assert_eq!(*deferred_reqs.borrow(), vec![77]);
    assert_eq!(*open_log.borrow(), vec![true]);
    assert_eq!(
        *lifecycle.borrow(),
        vec!["will_open", "did_open", "preview_commit"]
    );
    assert!(
        surface
            .store()
            .find_by_test_id("should-not-mount-in-native")
            .is_none()
    );

    // Monotonic revision strictly > base_deferred.revision (5).
    let updated_row = surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .unwrap();
    let def_view = read_context_menu_deferred(surface.store(), updated_row.deferred_resolution())
        .expect("nv.res.context_menu_deferred populated");
    assert!(
        def_view.revision() > 5,
        "deferred revision {} must strictly exceed prop revision 5",
        def_view.revision()
    );
    assert_eq!(def_view.find(77).unwrap().len(), 1);

    // DidClose clears local deferred entries cleanly.
    batch.clear();
    batch.push_context_menu_will_close(SurfaceId::ROOT, trigger, TimestampUs(6));
    batch.push_context_menu_did_close(SurfaceId::ROOT, trigger, TimestampUs(7));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(*open_log.borrow(), vec![true, false]);
    let after_close = surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .unwrap();
    let def_after = read_context_menu_deferred(surface.store(), after_close.deferred_resolution());
    assert!(def_after.is_none_or(|v| v.find(77).is_none()));
}

#[test]
fn custom_mode_popover_close_single_path_reusable_with_reactive_attrs_focus_and_submenus() {
    let picked: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let host_keys = Rc::new(Cell::new(0u32));
    let deferred_calls = Rc::new(Cell::new(0u32));
    let focus_scope_cell: Rc<RefCell<Option<LocalSignal<FocusScope>>>> =
        Rc::new(RefCell::new(None));
    let item_attrs_cell: Rc<RefCell<Option<LocalSignal<MenuActionAttributes>>>> =
        Rc::new(RefCell::new(None));

    let picked_a = Rc::clone(&picked);
    let picked_cb = Rc::clone(&picked);
    let picked_sub = Rc::clone(&picked);
    let picked_del = Rc::clone(&picked);
    let host_keys_cb = Rc::clone(&host_keys);
    let def_calls_cb = Rc::clone(&deferred_calls);
    let focus_cell_cb = Rc::clone(&focus_scope_cell);
    let attrs_cell_cb = Rc::clone(&item_attrs_cell);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let scope_sig = LocalSignal::new(FocusScope::new());
        nativeview_reactive::provide_context(scope_sig);
        *focus_cell_cb.borrow_mut() = Some(scope_sig);

        let checked = LocalSignal::new(MenuItemState::Off);
        let dyn_attrs = LocalSignal::new(MenuActionAttributes::DISABLED);
        let def_state = LocalSignal::new(DeferredState::Idle);
        *attrs_cell_cb.borrow_mut() = Some(dyn_attrs);

        let picked_a = Rc::clone(&picked_a);
        let picked_cb = Rc::clone(&picked_cb);
        let picked_sub = Rc::clone(&picked_sub);
        let picked_del = Rc::clone(&picked_del);
        let host_keys_cb = Rc::clone(&host_keys_cb);
        let def_calls_cb = Rc::clone(&def_calls_cb);

        let mut content_with = ModifierList::new();
        content_with.push(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |_| {
                host_keys_cb.set(host_keys_cb.get() + 1);
            }),
        });
        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder()
                    .id("cm-trigger")
                    .test_id("cm-trigger")
                    .children(AnyView::new(Text("Target")))
                    .build(),
                Deferred::builder()
                    .deferred_id(11)
                    .state(def_state)
                    .on_request(move |()| {
                        def_calls_cb.set(def_calls_cb.get() + 1);
                        def_state.set(DeferredState::Ready);
                    })
                    .loading(ChildrenFn::new(|| AnyView::new(Text("Loading"))))
                    .children(ChildrenFn::new(|| AnyView::new(Text("Loaded"))))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .with(content_with)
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
                                .test_id("item-dynamic")
                                .attributes(dyn_attrs)
                                .on_select(move |()| picked_del.borrow_mut().push("dyn"))
                                .children(AnyView::new(Text("Dynamic")))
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
                                        .id("explicit-sub-trigger")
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

    // P1 #1: Deferred must NOT eagerly trigger on_request while menu is closed!
    assert_eq!(
        deferred_calls.get(),
        0,
        "Deferred must wait until Custom menu opens"
    );

    // Open at pointer (128, 74).
    let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(10), 128.0, 74.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        deferred_calls.get(),
        1,
        "Deferred triggers reactively on open"
    );

    let content = surface.store().find_by_test_id("cm-content").unwrap();
    let ov = surface.store().try_row::<Overlay>(content).unwrap();
    assert_eq!(ov.layer(), OverlayLayer::Menu);
    assert!(
        ov.options()
            .contains(OverlayFlags::CLOSE_ON_ESCAPE | OverlayFlags::LIGHT_DISMISS)
    );
    assert_eq!(ov.return_focus_id(), "cm-trigger");

    // P0 #1: Web top-layer HtmlSemantics::popover = Auto.
    #[cfg(feature = "web-html")]
    {
        use nativeview_web_html::{HtmlSemantics, PopoverMode};
        let sem = surface.store().try_row::<HtmlSemantics>(content).unwrap();
        assert_eq!(sem.popover(), Some(PopoverMode::Auto));
        assert!(sem.data_nv_open());
    }

    // P1 #6: SubTrigger respects explicit id.
    let sub_trigger = surface.store().find_by_test_id("sub-trigger").unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<DebugId>(sub_trigger)
            .unwrap()
            .id(),
        "explicit-sub-trigger"
    );

    // P0 #2: Escape is NOT intercepted in KeyDown (bubbles to host, menu stays open until `close`
    // custom event arrives from Overlay/CloseWatcher).
    let mut keys = EventBatchBuf::new();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(15),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("cm-content").is_some());
    assert_eq!(
        host_keys.get(),
        1,
        "with modifier on persistent host must fire on 1st open"
    );

    // P1 #2: Reactive attributes toggle enables item-dynamic in-place without reordering!
    surface.run_in_runtime(|| {
        item_attrs_cell
            .borrow()
            .unwrap()
            .set(MenuActionAttributes::DESTRUCTIVE);
    });
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    // The first ArrowDown highlights Open, the next one item-dynamic (second visible item!), Enter
    // selects "dyn".
    keys.clear();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content,
        timestamp: TimestampUs(19),
        key: "ArrowDown",
        code: "ArrowDown",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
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
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(*picked.borrow(), vec!["dyn"]);
    assert!(surface.store().find_by_test_id("cm-content").is_none());

    // P1 #3: Focus restored to trigger in FocusScope on close.
    let active_after_close = surface.run_in_runtime(|| {
        focus_scope_cell
            .borrow()
            .unwrap()
            .with_untracked(|s| s.active().map(str::to_owned))
    });
    assert_eq!(active_after_close.as_deref(), Some("cm-trigger"));

    // P0 #4: Reopening menu preserves `with` modifier on persistent host!
    batch.clear();
    batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(30), 60.0, 40.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    let content2 = surface.store().find_by_test_id("cm-content").unwrap();

    // P1 #6: Hover opens SubContent with PositionMode::Absolute; ArrowLeft closes & clears open_sub.
    let sub_trigger2 = surface.store().find_by_test_id("sub-trigger").unwrap();
    let mut hover = EventBatchBuf::new();
    hover.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: sub_trigger2,
        timestamp: TimestampUs(35),
        event: InteractionEvent::PointerEnter,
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
    let sub_content = surface.store().find_by_test_id("sub-content").unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Layout>(sub_content)
            .unwrap()
            .position(),
        Position::Absolute,
        "SubContent must be positioned absolutely beside SubTrigger"
    );

    keys.clear();
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: sub_content,
        timestamp: TimestampUs(36),
        key: "ArrowLeft",
        code: "ArrowLeft",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    keys.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: content2,
        timestamp: TimestampUs(37),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(keys.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub-content").is_none());
    assert_eq!(
        host_keys.get(),
        2,
        "with modifier must survive close + reopen"
    );

    // Canonical close via `"close"` custom event closes Content and clears stale anchor_point.
    let mut close_ev = EventBatchBuf::new();
    close_ev.push_custom(SurfaceId::ROOT, content2, TimestampUs(40), "close", &[]);
    surface.dispatch_events(close_ev.as_validated());
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("cm-content").is_none());

    // CheckboxItem tri-state aria-checked verification.
    let mut reopen = EventBatchBuf::new();
    reopen.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(50), 10.0, 20.0);
    surface.dispatch_events(reopen.as_validated());
    surface.commit_to(FrameId(10), &mut headless).unwrap();
    let chk = surface.store().find_by_test_id("item-check").unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(chk)
            .unwrap()
            .checked(),
        Some(AriaTriState::False)
    );
}
