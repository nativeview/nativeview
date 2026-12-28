//! End-to-end Skia `DesktopSession` Visual Layout & Recomposition Inspector tests:
//!
//! 1. Exact margin (amber), border (yellow), padding (emerald), and content (sky blue) RGBA
//!    overlay pixels in `PixelBuffer` on a `margin: auto` + bordered + padded card.
//! 2. Paint-flash appearance on reactive update and smooth TTL decay back to
//!    `needs_next_frame() == false` (0% idle CPU).
//! 3. `PICKER_MODE` pointer move highlights node, primary click pins WITHOUT dispatching `Press`
//!    into the underlying button, `Escape` exits picker mode so clicks reach the app again, and
//!    `F12` / `Cmd|Ctrl+Shift+I` toggles inspector ON/OFF.
//! 4. `SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR` routes cleanly through `SkiaHostServices`.

use nativeview_tables::TestIdExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_host_services::{HostServiceProvider, ServiceError};
use nativeview_inspector_skia::{InspectorFlags, DEFAULT_FLASH_TTL};
use nativeview_reactive::LocalSignal;
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Layout;
use nativeview_view::{table_fn, Node, Text};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::services::SkiaHostServices;

use nativeview_test_support::rgb_l1;

use super::{DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};

#[test]
fn desktop_session_inspector_box_model_pixels_flashes_and_picker_isolation() {
    let presses = Arc::new(AtomicU32::new(0));
    let presses_for_app = Arc::clone(&presses);

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let count = LocalSignal::new(0u32);
        let p_clone = Arc::clone(&presses_for_app);
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(400.0)
                    .height_px(300.0)
                    .flex_col()
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new()
                    .test_id("insp-card")
                    .style(move || {
                        let card_bg = if count.get().is_multiple_of(2) {
                            ColorRgba::rgb(30, 41, 59)
                        } else {
                            ColorRgba::rgb(51, 65, 85)
                        };
                        TypedStyle::new()
                            .width_px(200.0)
                            .height_px(120.0)
                            .margin_top(30.0)
                            .padding(16.0)
                            .border(6.0, ColorRgba::rgb(71, 85, 105))
                            .bg(card_bg)
                    })
                    .with(table_fn(|tx, node| {
                        tx.edit::<Layout>(node)
                            .margin_left(Length::AUTO)
                            .margin_right(Length::AUTO);
                    }))
                    .child(
                        Node::new()
                            .test_id("insp-btn")
                            .style(
                                TypedStyle::new()
                                    .width_px(120.0)
                                    .height_px(40.0)
                                    .bg(ColorRgba::rgb(37, 99, 235)),
                            )
                            .on_press(move |_| {
                                count.set(count.get() + 1);
                                p_clone.fetch_add(1, Ordering::SeqCst);
                            })
                            .child(Text(move || format!("Clicks: {}", count.get()))),
                    ),
            )
    });

    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial render");
    assert_eq!(session.inspector_flags(), InspectorFlags::NONE);

    let card_id = session.store().find_by_test_id("insp-card").expect("insp-card");
    let btn_id = session.store().find_by_test_id("insp-btn").expect("insp-btn");
    let card_rect = session.layout_of(card_id).expect("card rect");
    let btn_rect = session.layout_of(btn_id).expect("btn rect");
    assert_eq!(card_rect.x, 100.0, "margin_x_auto must center 200px card in 400px root");

    // Capture baseline pixels BEFORE enabling inspector.
    let base_margin = session.pixel_buffer().get_rgb(50, 90).unwrap();
    let base_border = session.pixel_buffer().get_rgb(103, 90).unwrap();
    let base_padding = session.pixel_buffer().get_rgb(114, 90).unwrap();
    let base_content = session.pixel_buffer().get_rgb(250, 110).unwrap();

    // 1. Toggle Inspector ON via F12.
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::F12), None, ModifiersState::empty())
        .expect("F12 toggle on"));
    assert_eq!(session.inspector_flags(), InspectorFlags::ALL);

    // Pin the card and verify exact Taffy resolved box edges + RGBA pixels in every band.
    session.inspector_set_node(Some(card_id));
    let snap = session.inspector_snapshot_of(card_id).expect("card snapshot");
    assert_eq!(snap.edges.margin, [30.0, 100.0, 0.0, 100.0]);
    assert_eq!(snap.edges.border, [6.0, 6.0, 6.0, 6.0]);
    assert_eq!(snap.edges.padding, [16.0, 16.0, 16.0, 16.0]);

    let on_margin = session.pixel_buffer().get_rgb(50, 90).unwrap();
    let on_border = session.pixel_buffer().get_rgb(103, 90).unwrap();
    let on_padding = session.pixel_buffer().get_rgb(114, 90).unwrap();
    let on_content = session.pixel_buffer().get_rgb(250, 110).unwrap();
    assert!(rgb_l1(base_margin, on_margin) > 25 && on_margin.0 > on_margin.2, "margin amber: {base_margin:?} -> {on_margin:?}");
    assert!(rgb_l1(base_border, on_border) > 25 && on_border.0 > on_border.2 && on_border.1 > on_border.2, "border yellow: {base_border:?} -> {on_border:?}");
    assert!(rgb_l1(base_padding, on_padding) > 25 && on_padding.1 > on_padding.0, "padding emerald: {base_padding:?} -> {on_padding:?}");
    assert!(rgb_l1(base_content, on_content) > 25 && on_content.2 > on_content.0, "content sky blue: {base_content:?} -> {on_content:?}");

    // 2. PICKER_MODE: non-interactive card can be hovered & pinned via pointer (`hit_test_any`)!
    // Clicking in PICKER_MODE pins the node and exits PICKER_MODE so later motion doesn't unpin.
    session.inspector_set_node(None);
    session.set_inspector_flags(InspectorFlags::ALL);
    let card_px = card_rect.x + card_rect.width - 12.0;
    let card_py = card_rect.y + card_rect.height - 12.0;
    assert!(session.handle_pointer_move_logical(card_px, card_py).expect("hover non-interactive card"));
    assert_eq!(
        session.inspector_state().unwrap().hovered_node,
        Some(card_id),
        "inspector picker MUST hit non-interactive card"
    );
    assert!(session.handle_click_logical(card_px, card_py).expect("pin non-interactive card"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, Some(card_id));
    assert!(!session.inspector_flags().contains(InspectorFlags::PICKER_MODE));

    // Subsequent mouse motion must NOT unpin the card.
    let bx = btn_rect.x + btn_rect.width - 6.0;
    let by = btn_rect.y + btn_rect.height - 6.0;
    let _ = session.handle_pointer_move_logical(bx, by).expect("move after pin");
    assert_eq!(session.inspector_state().unwrap().pinned_node, Some(card_id));

    // Escape unpins the pinned card while keeping Inspector enabled.
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, ModifiersState::empty())
        .expect("Escape unpins card"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, None);

    // 3. Re-entering PICKER_MODE mid-press cancels active button press/capture cleanly, and
    //    clicking the button in PICKER_MODE pins it WITHOUT dispatching onpress!
    let _ = session
        .handle_pointer_down_logical(bx, by, 0, ModifiersState::empty())
        .expect("start press on button");
    assert!(session.backend().interaction_tracker().active().is_some());
    session.set_inspector_flags(InspectorFlags::ALL);
    assert!(
        session.backend().interaction_tracker().active().is_none(),
        "entering PICKER_MODE mid-press must cancel active pointer state"
    );
    assert!(session.handle_pointer_move_logical(bx, by).expect("picker move over button"));
    assert_eq!(session.inspector_state().unwrap().hovered_node, Some(btn_id));
    assert!(session.handle_click_logical(bx, by).expect("picker click on button"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, Some(btn_id));
    assert!(!session.inspector_flags().contains(InspectorFlags::PICKER_MODE));
    assert_eq!(
        presses.load(Ordering::SeqCst),
        0,
        "PICKER_MODE click must NOT dispatch Press into underlying button"
    );
    assert!(session.inspector_flags().contains(InspectorFlags::PAINT_FLASHES));

    // Repeat F12 key events must be ignored so holding F12 doesn't strobe the inspector.
    assert!(!session
        .handle_keyboard_input_with_repeat(&Key::Named(NamedKey::F12), None, ModifiersState::empty(), true)
        .expect("repeat F12 ignored"));
    assert!(session.inspector_flags().is_enabled());

    // Real button click now fires onpress AND spawns paint flashes that decay to 0% idle CPU!
    session.handle_click_logical(bx, by).expect("real button click");
    assert_eq!(presses.load(Ordering::SeqCst), 1, "button onpress must fire after exiting picker");
    assert!(
        session.needs_next_frame(),
        "reactive repaint must activate paint flashes requiring decay frames"
    );
    assert!(
        !session.inspector_state().unwrap().heat.active_flashes().is_empty(),
        "active_flashes must be populated after button repaint"
    );

    // Tick animations until flashes settle back to 0% idle CPU.
    let mut ticks = 0u8;
    while session.tick_animations() {
        ticks += 1;
        assert!(ticks <= DEFAULT_FLASH_TTL + 2, "flashes must settle within TTL");
    }
    assert!(ticks >= DEFAULT_FLASH_TTL - 1);
    assert!(!session.needs_next_frame());
    assert!(session.inspector_state().unwrap().heat.active_flashes().is_empty());

    // 4. Cmd+Shift+I toggles inspector OFF cleanly.
    let cmd_shift = ModifiersState::SUPER | ModifiersState::SHIFT;
    assert!(session
        .handle_keyboard_input(&Key::Character("I".into()), None, cmd_shift)
        .expect("Cmd+Shift+I toggles off"));
    assert_eq!(session.inspector_flags(), InspectorFlags::NONE);
    assert!(!session.needs_next_frame());
}

#[test]
fn desktop_session_inspector_hidpi_scale2_box_model_and_non_interactive_pick() {
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(300.0)
                    .height_px(200.0)
                    .flex_col()
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new().test_id("hidpi-card").style(
                    TypedStyle::new()
                        .width_px(160.0)
                        .height_px(100.0)
                        .margin_top(20.0)
                        .margin_left(40.0)
                        .padding(12.0)
                        .border(4.0, ColorRgba::rgb(71, 85, 105))
                        .bg(ColorRgba::rgb(30, 41, 59)),
                ),
            )
    });
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 2.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial HiDPI render");
    let card_id = session.store().find_by_test_id("hidpi-card").expect("hidpi-card");
    assert_eq!(session.pixel_buffer().width(), 600);
    assert_eq!(session.pixel_buffer().height(), 400);

    // Physical sample coords at 2x scale: logical (20, 70) -> physical (40, 140) margin;
    // logical (42, 70) -> physical (84, 140) border; logical (50, 70) -> physical (100, 140) padding;
    // logical (120, 70) -> physical (240, 140) content.
    let base_m = session.pixel_buffer().get_rgb(40, 140).unwrap();
    let base_p = session.pixel_buffer().get_rgb(100, 140).unwrap();
    let base_c = session.pixel_buffer().get_rgb(240, 140).unwrap();

    session.set_inspector_flags(InspectorFlags::ALL);
    assert!(session.handle_click_logical(120.0, 70.0).expect("HiDPI pin non-interactive card"));
    assert_eq!(session.inspector_state().unwrap().pinned_node, Some(card_id));

    let on_m = session.pixel_buffer().get_rgb(40, 140).unwrap();
    let on_p = session.pixel_buffer().get_rgb(100, 140).unwrap();
    let on_c = session.pixel_buffer().get_rgb(240, 140).unwrap();
    assert!(rgb_l1(base_m, on_m) > 25 && on_m.0 > on_m.2, "2x margin amber: {base_m:?} -> {on_m:?}");
    assert!(rgb_l1(base_p, on_p) > 25 && on_p.1 > on_p.0, "2x padding emerald: {base_p:?} -> {on_p:?}");
    assert!(rgb_l1(base_c, on_c) > 25 && on_c.2 > on_c.0, "2x content sky blue: {base_c:?} -> {on_c:?}");
}

#[test]
fn skia_host_services_handles_window_set_inspector() {
    let _lock = super::services_tests::DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let services = SkiaHostServices::new();
    services
        .invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[])
        .expect("empty toggle payload succeeds");
    assert_eq!(services.take_pending_inspector(), Some((0, None)));

    services
        .invoke_raw_with_id_for_owner(
            42,
            SERVICE_WINDOW,
            METHOD_WINDOW_SET_INSPECTOR,
            1,
            &[InspectorFlags::BOX_MODEL.bits()],
        )
        .expect("explicit bitmask with owner succeeds");
    assert_eq!(
        services.take_pending_inspector(),
        Some((42, Some(InspectorFlags::BOX_MODEL.bits())))
    );

    let err = services
        .invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[1, 2])
        .expect_err("payload len > 1 must return InvalidArg");
    assert!(matches!(err, ServiceError::InvalidArg(_)));
}

#[test]
fn desktop_session_devtools_protocol_tree_hit_test_and_live_pixel_override() {
    use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse, WireValue};

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(300.0)
                    .height_px(200.0)
                    .flex_col()
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new()
                    .test_id("dt-card")
                    .style(
                        TypedStyle::new()
                            .width_px(160.0)
                            .height_px(80.0)
                            .margin_top(20.0)
                            .margin_left(20.0)
                            .padding(12.0)
                            .bg(ColorRgba::rgb(37, 99, 235)),
                    )
                    .child(Text("DevTools Live")),
            )
    });

    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial render");

    let base_px = session.pixel_buffer().get_rgb(50, 50).unwrap();
    assert!(rgb_l1(base_px, (37, 99, 235)) < 8, "initial blue card pixel: {base_px:?}");

    // 1. GetTree returns live laid-out card with test_id and geometry.
    let (tree_bytes, _) = session.handle_devtools_request(
        &DevToolsRequest::GetTree { root: None, max_depth: 0 }.to_bytes().unwrap(),
    );
    let DevToolsResponse::Tree(tree) = DevToolsResponse::from_bytes(&tree_bytes).unwrap() else {
        panic!("expected Tree");
    };
    let card = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("dt-card")).unwrap();
    let r = card.rect.expect("card rect");
    assert!((r.x - 20.0).abs() < 0.5 && (r.y - 20.0).abs() < 0.5);

    // 2. HitTest at (50, 50) hits the card (or its text child) with card in ancestor chain.
    let (hit_bytes, _) = session.handle_devtools_request(
        &DevToolsRequest::HitTest { x: 50.0, y: 50.0, select: true }.to_bytes().unwrap(),
    );
    let DevToolsResponse::HitTest(hit) = DevToolsResponse::from_bytes(&hit_bytes).unwrap() else {
        panic!("expected HitTest");
    };
    assert!(hit.ancestors.contains(&card.node_id.raw()));

    // 3. Live ephemeral SetFieldOverride changes the rendered pixel to #ff0055!
    let (set_bytes, redraw) = session.handle_devtools_request(
        &DevToolsRequest::SetFieldOverride {
            node_id: card.node_id.raw(),
            table: "nv.visual".into(),
            field: "background".into(),
            value: WireValue::None,
            raw_text: Some("#ff0055".into()),
        }
        .to_bytes()
        .unwrap(),
    );
    assert!(redraw);
    assert!(matches!(DevToolsResponse::from_bytes(&set_bytes).unwrap(), DevToolsResponse::Ack { ok: true, .. }));
    let hot_px = session.pixel_buffer().get_rgb(50, 50).unwrap();
    assert!(rgb_l1(hot_px, (255, 0, 85)) < 8, "overridden pixel should be #ff0055, got {hot_px:?}");

    // 4. ResetOverrides restores the exact original blue pixel!
    let (reset_bytes, redraw) = session.handle_devtools_request(
        &DevToolsRequest::ResetOverrides { node_id: Some(card.node_id.raw()) }.to_bytes().unwrap(),
    );
    assert!(redraw);
    assert!(matches!(DevToolsResponse::from_bytes(&reset_bytes).unwrap(), DevToolsResponse::Ack { ok: true, .. }));
    let restored_px = session.pixel_buffer().get_rgb(50, 50).unwrap();
    assert!(rgb_l1(restored_px, (37, 99, 235)) < 8, "restored blue pixel: {restored_px:?}");
}
