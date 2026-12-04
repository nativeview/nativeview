//! Extended loopback E2E verification of `nv pair` `PairByteTransport` forwarding for non-Wave-1
//! Direct-FFI modules (`desktop-menu`, `app-scene`, `haptics`), hosted in `nativeview-xtask` so
//! `nativeview-cli` stays strictly within the Wave 1 publishable closure.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{HostServiceId, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_app_scene::spec::wire::WireAppSceneClient;
use nativeview_app_scene::spec::AppSceneBackend as GeneratedAppSceneBackend;
use nativeview_app_scene::{
    box_app_scene_backend_host_ops, box_app_scene_host_ops, decode_app_scene_presence_changed,
    decode_app_scene_surface_lifecycle, emit_app_scene_presence_changed,
    emit_app_scene_surface_lifecycle, AppPresence, DirectAppSceneClient, MemoryAppScene,
    SurfaceLifecycleKind, SurfaceOpenSpec, NV_MOD_APP_SCENE_SERVICE_ID,
};
use nativeview_cli::pair_host::PairByteTransport;
use nativeview_desktop_menu::spec::wire::WireDesktopMenuClient;
use nativeview_desktop_menu::spec::DesktopMenuBackend as GeneratedDesktopMenuBackend;
use nativeview_desktop_menu::{
    box_desktop_menu_backend_host_ops, box_desktop_menu_host_ops,
    decode_desktop_menu_tray_activated, emit_desktop_menu_tray_activated, DirectDesktopMenuClient,
    MemoryDesktopMenu, TrayAnchorRect, TrayIconSpec, TrayTrigger, NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_haptics::spec::wire::WireHapticsClient;
use nativeview_haptics::{box_haptics_host_ops, DirectHapticsClient, HapticsBackend, MemoryHaptics};
use nativeview_wire::{NvWireServer, NvWireServerConfig};
use nv_runtime::{
    nv_runtime_direct_event_sink, DirectDrainScratch, DirectEventHub, DirectSurfaceQueue,
    RuntimeBuilder, WakeBridge,
};

static GLOBAL_REG_LOCK: Mutex<()> = Mutex::new(());

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred()
}

#[test]
fn pair_loopback_tunnels_desktop_menu_app_scene_and_haptics_rpc() {
    let _guard = GLOBAL_REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    DirectEventHub::global().clear_retained();

    let device_menu = Arc::new(MemoryDesktopMenu::new());
    let device_menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&device_menu));
    assert!(device_menu_ops.register_global().is_ok());

    let device_scene = Arc::new(MemoryAppScene::new());
    let device_scene_ops = box_app_scene_backend_host_ops(Arc::clone(&device_scene));
    assert!(device_scene_ops.register_global().is_ok());

    let device_haptics = Arc::new(MemoryHaptics::new());
    let device_haptics_ops = box_haptics_host_ops(Arc::clone(&device_haptics));
    assert!(device_haptics_ops.register_global().is_ok());

    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let token = "pair-v1-app-scene-menu-token";
    let mut cfg = NvWireServerConfig::new(bind, bind, token);
    cfg.cert_sans.push("127.0.0.1".to_owned());
    let server = NvWireServer::bind_sync(cfg).expect("bind loopback NvWireServer");

    let dev_event_hub = Arc::new(DirectEventHub::new());
    let dev_surface_tok = SurfaceToken::new(SurfaceId::new(19, 1), 1);
    let dev_queue = Arc::new(DirectSurfaceQueue::new(Arc::new(WakeBridge::new())));
    dev_event_hub.register_surface(dev_surface_tok, Arc::clone(&dev_queue));
    let transport = PairByteTransport::attach_with_event_hub(
        &server,
        Arc::clone(&dev_event_hub),
        Duration::from_secs(5),
    )
    .expect("attach PairByteTransport");

    let menu_ops = box_desktop_menu_host_ops(Arc::new(WireDesktopMenuClient::new(transport.clone())));
    let scene_ops = box_app_scene_host_ops(Arc::new(WireAppSceneClient::new(transport.clone())));
    let haptics_ops = box_haptics_host_ops(Arc::new(WireHapticsClient::new(transport.clone())));

    let uri = format!(
        "nv://pair?host=127.0.0.1&quic={}&wss={}&token={}&cert_hash={}",
        server.quic_addr().port(),
        server.wss_addr().port(),
        token,
        server.cert_sha256_hex(),
    );
    let mut device_runtime = RuntimeBuilder::new().build();
    device_runtime
        .pair_connect(&uri, token)
        .expect("SurfaceRuntime::pair_connect");
    assert!(wait_until(Duration::from_secs(5), || {
        device_runtime.pair_is_connected() && transport.has_connected_peer()
    }));

    let haptics_client =
        DirectHapticsClient::from_owned_ops(&haptics_ops, SurfaceToken::NULL)
            .expect("DirectHapticsClient");
    haptics_client.selection().expect("remote haptics selection");
    assert_eq!(device_haptics.log().len(), 1);

    let menu_client =
        DirectDesktopMenuClient::from_owned_ops(&menu_ops, SurfaceToken::NULL)
            .expect("DirectDesktopMenuClient");
    assert!(menu_client.capabilities().expect("remote menu capabilities").has_system_tray);
    menu_client
        .set_tray_icon(TrayIconSpec {
            tray_id: 7,
            title: "42%".into(),
            tooltip: "Sync".into(),
            accessible_label: "Sync status".into(),
            icon_frames: Vec::new(),
            is_template: true,
            visible: true,
            menu_on_left_click: false,
            menu_items: Vec::new(),
        })
        .expect("remote set_tray_icon");
    assert!(menu_client.get_tray_anchor_rect(7).expect("remote anchor rect").is_some());
    menu_client.remove_tray_icon(7).expect("remote remove_tray_icon");

    let scene_client =
        DirectAppSceneClient::from_owned_ops(&scene_ops, SurfaceToken::NULL)
            .expect("DirectAppSceneClient");
    let scene_caps = scene_client.capabilities().expect("remote app-scene capabilities");
    assert!(scene_caps.supports_multi_surface && scene_caps.supports_app_badge);
    scene_client.set_app_presence(AppPresence::Adaptive).expect("remote set_app_presence");
    scene_client.set_app_badge(Some("5".to_owned())).expect("remote set_app_badge");
    assert_eq!(device_scene.badge().as_deref(), Some("5"));

    let sid = scene_client
        .open_surface(SurfaceOpenSpec::primary("main", "Paired App", 800.0, 600.0))
        .expect("remote open_surface");
    assert_ne!(sid, 0);
    assert!(!scene_client.list_displays().expect("remote list_displays").is_empty());
    scene_client.close_surface(sid, true).expect("remote close_surface");
    assert_eq!(device_scene.open_surface_count(), 0);
    assert_eq!(
        scene_client.set_app_badge(Some("bad\0ctl".to_owned())),
        Err(NvModStatus::InvalidArg)
    );

    let sink = nv_runtime_direct_event_sink();
    assert!(emit_desktop_menu_tray_activated(
        sink,
        SurfaceToken::NULL,
        7,
        TrayTrigger::LeftClick,
        TrayAnchorRect::default(),
    )
    .is_ok());
    assert!(emit_app_scene_surface_lifecycle(
        sink,
        SurfaceToken::NULL,
        sid,
        SurfaceLifecycleKind::Opened,
    )
    .is_ok());
    assert!(emit_app_scene_presence_changed(
        sink,
        SurfaceToken::NULL,
        AppPresence::Adaptive,
    )
    .is_ok());

    let mut seen = (false, false, false);
    let mut scratch = DirectDrainScratch::default();
    assert!(wait_until(Duration::from_secs(5), || {
        let _ = dev_queue.drain_with(
            &mut scratch,
            &mut seen,
            |_, _, _, _| false,
            |st, svc: HostServiceId, _ev_id, _flags, payload| {
                if svc == NV_MOD_DESKTOP_MENU_SERVICE_ID {
                    if let Ok(act) = decode_desktop_menu_tray_activated(payload)
                        && act.tray_id == 7
                        && act.trigger == TrayTrigger::LeftClick
                    {
                        st.0 = true;
                    }
                } else if svc == NV_MOD_APP_SCENE_SERVICE_ID {
                    if let Ok(lc) = decode_app_scene_surface_lifecycle(payload)
                        && lc.surface_id == sid
                        && lc.kind == SurfaceLifecycleKind::Opened
                    {
                        st.1 = true;
                    } else if let Ok(pr) = decode_app_scene_presence_changed(payload)
                        && pr.presence == AppPresence::Adaptive
                    {
                        st.2 = true;
                    }
                }
                true
            },
        );
        seen.0 && seen.1 && seen.2
    }));

    device_runtime.pair_disconnect().expect("pair_disconnect");
    transport.shutdown();
    server.shutdown();
    DirectEventHub::global().clear_retained();
}
