//! Headless Skia shell E2E verification for `nv.context_menu` (`ContextMenuSkiaSystem`):
//! right-click opening, unclipped top-layer `PaintLayer` compositing, interactive `MenuAccessory`
//! clicks (keep-open + `dismiss_revision` dismissal), `Shift+F10` keyboard invocation & navigation,
//! and live `ContextMenuDeferred` resolution across commits.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, ContextMenuItem, ContextMenuSpec,
    MenuAction, PreviewConfig,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_ui::primitives::context_menu::{
    self, use_context_menu_dismiss, DeferredState,
};
use nativeview_ui::PresentationPolicy;
use nativeview_view::{AnyView, ChildrenFn, Node, Text};
use winit::keyboard::ModifiersState;

use super::services_tests::DIRECT_REGISTRY_TEST_LOCK;
use super::{DesktopPreviewOptions, DesktopWindowHost};
use crate::services::SkiaHostServices;

#[test]
fn skia_shell_context_menu_right_click_top_layer_paint_accessories_and_dismiss_revision() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let log: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let log_open = Arc::clone(&log);
    let log_close = Arc::clone(&log);
    let log_act = Arc::clone(&log);
    let log_keep = Arc::clone(&log);
    let log_dismiss = Arc::clone(&log);
    let log_bg = Arc::clone(&log);

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let log_open = Arc::clone(&log_open);
        let log_close = Arc::clone(&log_close);
        let log_act = Arc::clone(&log_act);
        let log_keep = Arc::clone(&log_keep);
        let log_dismiss = Arc::clone(&log_dismiss);
        let log_bg = Arc::clone(&log_bg);

        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Pin").keeps_menu_presented().into(),
            MenuAction::new(2, "Delete").destructive().into(),
        ])
        .title("Card")
        .preview(PreviewConfig::default().size(200.0, 80.0));

        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(640.0)
                    .height_px(480.0)
                    .padding_x(24.0)
                    .padding_y(24.0)
                    .background(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                context_menu::Root::builder()
                    .presentation(PresentationPolicy::NATIVE)
                    .spec(spec)
                    .on_did_open(move |()| log_open.lock().unwrap().push("did_open"))
                    .on_did_close(move |()| log_close.lock().unwrap().push("did_close"))
                    .on_action(move |id| {
                        log_act
                            .lock()
                            .unwrap()
                            .push(if id == 1 { "act:1" } else { "act:2" });
                    })
                    .children(AnyView::new((
                        context_menu::Trigger::builder()
                            .test_id("cm-trigger")
                            .nv_style(
                                TypedStyle::new()
                                    .width_px(140.0)
                                    .height_px(44.0)
                                    .background(ColorRgba::rgb(30, 41, 59)),
                            )
                            .children(AnyView::new(Text("Right-click me")))
                            .build(),
                        context_menu::Preview::builder()
                            .children(ChildrenFn::new(|| AnyView::new(Text("Lifted Preview"))))
                            .build(),
                        context_menu::Accessory::builder()
                            .location(AccessoryLocation::Preview)
                            .edge(AccessoryEdge::Top)
                            .alignment(AccessoryAlignment::Center)
                            .offset_x(0.0)
                            .offset_y(-10.0)
                            .interactive(true)
                            .nv_style(TypedStyle::new().flex_row().width_px(160.0).height_px(36.0))
                            .children(ChildrenFn::new(move || {
                                let dismiss = use_context_menu_dismiss();
                                let lk = Arc::clone(&log_keep);
                                let ld = Arc::clone(&log_dismiss);
                                AnyView::new((
                                    Node::new()
                                        .test_id("acc-keep")
                                        .on_press(move |_| lk.lock().unwrap().push("acc:keep"))
                                        .child(Text("👍")),
                                    Node::new()
                                        .test_id("acc-dismiss")
                                        .on_press(move |_| {
                                            ld.lock().unwrap().push("acc:dismiss");
                                            dismiss.call(());
                                        })
                                        .child(Text("🔥")),
                                ))
                            }))
                            .build(),
                    )))
                    .build(),
            )
            .child(
                Node::new()
                    .test_id("bg-btn")
                    .style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(480.0)
                            .inset_top_px(380.0)
                            .width_px(120.0)
                            .height_px(40.0),
                    )
                    .on_press(move |_| log_bg.lock().unwrap().push("bg_press"))
                    .child(Text("Bg")),
            )
    });

    let opts = DesktopPreviewOptions {
        width: 640.0,
        height: 480.0,
        scale_factor: 1.0,
        clear_color: ColorRgba::rgb(15, 23, 42),
        show_hud: false,
        ..Default::default()
    };
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, opts, SkiaHostServices::new())
        .expect("skia shell host");
    host.session_mut().expect("session").render_and_rasterize().expect("initial render");
    assert!(!host.session().expect("session").has_open_transient_overlay());

    let trigger_id = host.session().expect("session").store().find_by_test_id("cm-trigger").expect("trigger");
    let trig_rect = host.session().expect("session").layout_of(trigger_id).expect("trigger rect");
    let before_open = host.session().expect("session").pixel_buffer().clone();

    // 1. Secondary click (button = 2) inside trigger opens the context menu and paints top-layer
    //    overlay pixels well outside the 140x44 trigger bounds.
    let cx = trig_rect.x + trig_rect.width * 0.5;
    let cy = trig_rect.y + trig_rect.height * 0.5;
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(cx, cy, 2, ModifiersState::empty())
            .expect("right click")
    );
    assert!(host.session().expect("session").has_open_transient_overlay());
    assert!(log.lock().unwrap().contains(&"did_open"));

    // Verify top-layer paint actually drew outside the trigger rect (not clipped by trigger).
    let after_open = host.session().expect("session").pixel_buffer();
    let mut changed_outside_trigger = 0usize;
    for y in (trig_rect.y as u32 + trig_rect.height as u32 + 4)..470 {
        for x in 10..630 {
            if after_open.get_rgb(x, y) != before_open.get_rgb(x, y) {
                changed_outside_trigger += 1;
            }
        }
    }
    assert!(
        changed_outside_trigger > 500,
        "expected unclipped top-layer context menu pixels outside trigger rect, got {changed_outside_trigger}"
    );

    // 2. Find the placed interactive accessory from the live `ContextMenuSkiaSystem` in registry
    //    or via deterministic stack coordinates; click first reaction button -> keeps menu open!
    let store_ref = host.session().expect("session").store();
    let acc_keep = store_ref.find_by_test_id("acc-keep").expect("acc-keep");
    let acc_dismiss = store_ref.find_by_test_id("acc-dismiss").expect("acc-dismiss");
    // Locate accessory button centers by computing the exact same stack layout used by Skia!
    let mut dummy_ev = nativeview_abi::EventBatchBuf::new();
    let probe = nativeview_context_menu_skia::ContextMenuPopupState::open(
        host.session().expect("session").store(),
        trigger_id,
        cx,
        cy,
        640.0,
        480.0,
        SurfaceId::ROOT,
        nativeview_abi::TimestampUs::ZERO,
        &mut dummy_ev,
    )
    .expect("probe popup");
    let keep_hit = probe.accessories[0]
        .child_hits
        .iter()
        .find(|c| c.node_id == acc_keep)
        .expect("keep child hit");
    let dismiss_hit = probe.accessories[0]
        .child_hits
        .iter()
        .find(|c| c.node_id == acc_dismiss)
        .expect("dismiss child hit");

    // Hover move while open does not leak or crash.
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_move_logical(probe.origin_x + 20.0, probe.origin_y + 40.0)
        .expect("hover");
    assert!(host.session().expect("session").has_open_transient_overlay());

    // Click "acc-keep": dispatches Press to acc-keep and keeps the menu open!
    let kx = keep_hit.x + keep_hit.width * 0.5;
    let ky = keep_hit.y + keep_hit.height * 0.5;
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(kx, ky, 0, ModifiersState::empty())
            .expect("click keep")
    );
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(kx, ky, 0, ModifiersState::empty())
        .expect("up keep");
    assert!(host.session().expect("session").has_open_transient_overlay(), "interactive accessory click keeps menu open");
    assert!(log.lock().unwrap().contains(&"acc:keep"));

    // 3. Click "acc-dismiss": invokes `use_context_menu_dismiss()` -> bumps `dismiss_revision` ->
    //    post-commit sync closes menu and emits `WillClose`/`DidClose`.
    let dx = dismiss_hit.x + dismiss_hit.width * 0.5;
    let dy = dismiss_hit.y + dismiss_hit.height * 0.5;
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(dx, dy, 0, ModifiersState::empty())
            .expect("click dismiss")
    );
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(dx, dy, 0, ModifiersState::empty())
        .expect("up dismiss");
    assert!(!host.session().expect("session").has_open_transient_overlay(), "dismiss_revision bump must close menu");
    assert!(log.lock().unwrap().contains(&"acc:dismiss"));
    assert!(log.lock().unwrap().contains(&"did_close"));

    // 4. Reopen and light-dismiss over the background button: must close menu and NOT press bg-btn!
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(cx, cy, 2, ModifiersState::empty())
            .expect("reopen")
    );
    assert!(host.session().expect("session").has_open_transient_overlay());
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(520.0, 400.0, 0, ModifiersState::empty())
            .expect("light dismiss down")
    );
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(520.0, 400.0, 0, ModifiersState::empty())
        .expect("light dismiss up");
    assert!(!host.session().expect("session").has_open_transient_overlay());
    assert!(
        !log.lock().unwrap().contains(&"bg_press"),
        "light-dismiss pointer-up must not leak Press to underlying scene"
    );

    // 5. Continuous hold -> drag -> release scrub onto interactive accessory: right-button down
    //    opens menu, drag directly onto `acc-dismiss` while held, release -> fires `acc:dismiss`
    //    and closes menu in one continuous gesture!
    log.lock().unwrap().clear();
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_down_logical(cx, cy, 2, ModifiersState::empty())
            .expect("scrub reopen")
    );
    assert!(host.session().expect("session").has_open_transient_overlay());
    assert!(
        host.session_mut().expect("session")
            .handle_pointer_move_logical(dx, dy)
            .expect("scrub move onto dismiss")
    );
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(dx, dy, 2, ModifiersState::empty())
        .expect("scrub release");
    assert!(log.lock().unwrap().contains(&"acc:dismiss"), "release over scrubbed accessory must fire Press");
    assert!(!host.session().expect("session").has_open_transient_overlay(), "dismiss accessory must close menu on scrub release");
}

#[test]
fn skia_shell_context_menu_shift_f10_keyboard_navigation_and_deferred_resolution() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let actions: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let closed_count: Arc<Mutex<u32>> = Arc::new(Mutex::new(0));
    let actions_cb = Arc::clone(&actions);
    let closed_cb = Arc::clone(&closed_count);

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let actions_cb = Arc::clone(&actions_cb);
        let closed_cb = Arc::clone(&closed_cb);
        let def_state = LocalSignal::new(DeferredState::Idle);
        let resolved: LocalSignal<Option<Vec<ContextMenuItem>>> = LocalSignal::new(None);
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(10, "Copy").into(),
            ContextMenuItem::Deferred { deferred_id: 77 },
            MenuAction::new(20, "Delete").destructive().into(),
        ]);
        Node::new()
            .style(TypedStyle::new().width_px(640.0).height_px(480.0).padding_x(20.0).padding_y(20.0))
            .child(
                context_menu::Root::builder()
                    .presentation(PresentationPolicy::NATIVE)
                    .spec(spec)
                    .on_action(move |id| actions_cb.lock().unwrap().push(id))
                    .on_did_close(move |()| *closed_cb.lock().unwrap() += 1)
                    .children(AnyView::new((
                        context_menu::Trigger::builder()
                            .test_id("kbd-trigger")
                            .nv_style(TypedStyle::new().width_px(160.0).height_px(44.0))
                            .with(nativeview_view::ModifierList::new().with(
                                nativeview_view::table_fn(|tx, node| {
                                    tx.edit::<nativeview_tables::tables::Interaction>(node)
                                        .focusable(true);
                                }),
                            ))
                            .children(AnyView::new(Text("Focus target")))
                            .build(),
                        context_menu::Deferred::builder()
                            .deferred_id(77)
                            .state(move || def_state.get())
                            .resolved_items(move || resolved.get())
                            .on_request(move |()| {
                                def_state.set(DeferredState::Ready);
                                resolved.set(Some(vec![MenuAction::new(78, "Translate").into()]));
                            })
                            .loading(ChildrenFn::new(|| AnyView::new(Text("Loading"))))
                            .children(ChildrenFn::new(|| AnyView::new(Text("Ready"))))
                            .build(),
                    )))
                    .build(),
            )
    });

    let opts = DesktopPreviewOptions {
        width: 640.0,
        height: 480.0,
        scale_factor: 1.0,
        show_hud: false,
        ..Default::default()
    };
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, opts, SkiaHostServices::new())
        .expect("skia shell host");
    host.session_mut().expect("session").render_and_rasterize().expect("initial render");

    let trigger_id = host.session().expect("session").store().find_by_test_id("kbd-trigger").expect("trigger");
    assert!(host.session_mut().expect("session").focus_node(Some(trigger_id)).expect("focus"));

    // 1. Shift+F10 opens the context menu and resolves Deferred(77) -> Action(78) live!
    assert!(
        host.session_mut().expect("session")
            .handle_keydown("F10", false, false, true, false)
            .expect("Shift+F10")
    );
    assert!(host.session().expect("session").has_open_transient_overlay(), "Shift+F10 must open context menu");

    // 2. ArrowDown moves from Copy (10) -> Translate (78, resolved from Deferred 77!), Enter activates 78 & closes!
    assert!(
        host.session_mut().expect("session")
            .handle_keydown("ArrowDown", false, false, false, false)
            .expect("ArrowDown")
    );
    assert!(
        host.session_mut().expect("session")
            .handle_keydown("Enter", false, false, false, false)
            .expect("Enter")
    );
    assert!(!host.session().expect("session").has_open_transient_overlay());
    assert_eq!(*actions.lock().unwrap(), vec![78], "resolved deferred item 78 must be navigable and activatable");
    assert_eq!(*closed_count.lock().unwrap(), 1);

    // 3. Reopen via Shift+F10 and dismiss via Escape without triggering any action.
    assert!(
        host.session_mut().expect("session")
            .handle_keydown("F10", false, false, true, false)
            .expect("Shift+F10 reopen")
    );
    assert!(host.session().expect("session").has_open_transient_overlay());
    assert!(
        host.session_mut().expect("session")
            .handle_keydown("Escape", false, false, false, false)
            .expect("Escape")
    );
    assert!(!host.session().expect("session").has_open_transient_overlay());
    assert_eq!(*actions.lock().unwrap(), vec![78]);
    assert_eq!(*closed_count.lock().unwrap(), 2);
}

#[test]
fn skia_shell_custom_context_menu_mouse_down_scrub_and_short_right_click() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let picked: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let picked_a = Arc::clone(&picked);
    let picked_b = Arc::clone(&picked);
    let transitions = Arc::new(Mutex::new(Vec::new()));
    let changes = Arc::clone(&transitions);

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let picked_a = Arc::clone(&picked_a);
        let picked_b = Arc::clone(&picked_b);
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(640.0)
                    .height_px(480.0)
                    .padding_x(24.0)
                    .padding_y(24.0),
            )
            .child(
                context_menu::Root::builder()
                    .presentation(PresentationPolicy::CUSTOM)
                    .on_open_change(move |open| changes.lock().unwrap().push(open))
                    .children(AnyView::new((
                        context_menu::Trigger::builder()
                            .test_id("custom-cm-trigger")
                            .nv_style(
                                TypedStyle::new()
                                    .width_px(160.0)
                                    .height_px(48.0)
                                    .background(ColorRgba::rgb(30, 41, 59)),
                            )
                            .children(AnyView::new(Text("Custom Right-Click")))
                            .build(),
                        context_menu::Content::builder()
                            .nv_style(
                                TypedStyle::new()
                                    .width_px(200.0)
                                    .background(ColorRgba::rgb(255, 255, 255)),
                            )
                            .children(ChildrenFn::new(move || {
                                let pa = Arc::clone(&picked_a);
                                let pb = Arc::clone(&picked_b);
                                AnyView::new((
                                    context_menu::Item::builder()
                                        .test_id("custom-item-a")
                                        .nv_style(TypedStyle::new().height_px(36.0))
                                        .on_select(move |()| pa.lock().unwrap_or_else(|e| e.into_inner()).push("a"))
                                        .children(AnyView::new(Text("Rename")))
                                        .build(),
                                    context_menu::Item::builder()
                                        .test_id("custom-item-b")
                                        .nv_style(TypedStyle::new().height_px(36.0))
                                        .on_select(move |()| pb.lock().unwrap_or_else(|e| e.into_inner()).push("b"))
                                        .children(AnyView::new(Text("Duplicate")))
                                        .build(),
                                ))
                            }))
                            .build(),
                    )))
                    .build(),
            )
    });

    let opts = DesktopPreviewOptions {
        width: 640.0,
        height: 480.0,
        scale_factor: 1.0,
        show_hud: false,
        ..Default::default()
    };
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, opts, SkiaHostServices::new())
        .expect("skia shell host");
    host.session_mut().expect("session")
        .replica_mut()
        .backend_mut()
        .layout_tree_mut()
        .scene_mut()
        .set_context_menu_on_secondary_down(true);
    host.session_mut().expect("session").render_and_rasterize().expect("initial render");

    let trigger_id = host.session().expect("session").store().find_by_test_id("custom-cm-trigger").expect("trigger");
    let trig = host.session().expect("session").layout_of(trigger_id).expect("trigger rect");
    let (cx, cy) = (trig.x + trig.width * 0.5, trig.y + trig.height * 0.5);

    // 1. Short right-click opens on button-down and stays open on release without selecting anything.
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_down_logical(cx, cy, 2, ModifiersState::empty())
        .expect("right down");
    assert!(
        host.session().expect("session").store().find_by_test_id("custom-item-b").is_some(),
        "Custom context menu must open immediately on secondary button-down"
    );
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(cx + 2.0, cy + 2.0, 2, ModifiersState::empty())
        .expect("short right up");
    assert!(picked.lock().unwrap_or_else(|e| e.into_inner()).is_empty(), "short right-click must not select an item");
    assert!(
        host.session().expect("session").store().find_by_test_id("custom-item-b").is_some(),
        "short right-click must leave Custom menu open"
    );

    // The logical close precedes the exit animation and eventual unmount.
    let _ = host.session_mut().expect("session").handle_keydown("Escape", false, false, false, false).expect("esc");
    assert_eq!(*transitions.lock().unwrap(), [true, false]);
    super::wait_for_unmount(host.session_mut().expect("session"), "custom-item-b");

    // 2. Continuous right button-down -> drag onto item B -> release activates item B and closes!
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_down_logical(cx, cy, 2, ModifiersState::empty())
        .expect("scrub down");
    let item_b = host.session().expect("session").store().find_by_test_id("custom-item-b").expect("item b");
    let br = host.session().expect("session").layout_of(item_b).expect("item b rect");
    let (bx, by) = (br.x + br.width * 0.5, br.y + br.height * 0.5);
    let _ = host.session_mut().expect("session").handle_pointer_move_logical(bx, by).expect("scrub move");
    let _ = host
        .session_mut().expect("session")
        .handle_pointer_up_logical_ex(bx, by, 2, ModifiersState::empty())
        .expect("scrub up");
    assert_eq!(*transitions.lock().unwrap(), [true, false, true, false]);
    assert_eq!(*picked.lock().unwrap_or_else(|e| e.into_inner()), vec!["b"], "hold -> drag -> release must activate item B");
    super::wait_for_unmount(host.session_mut().expect("session"), "custom-item-b");
}
