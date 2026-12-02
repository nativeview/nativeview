//! Loopback end-to-end verification of `nve pair` remote `ByteTransport` forwarding:
//! dev-machine `NveWireServer` + `PairByteTransport` + `PairHostRegistration` <-> paired-device
//! `nve_runtime::SurfaceRuntime::pair_connect` over real TLS/QUIC/WSS loopback.
//!
//! Covers:
//! 1. >16 KiB (`32 KiB`) UTF-8 `DirectClipboardClient::write_text` + `read_text` + `has_text` + `clear`
//! 2. `DirectSystemEnvClient::get_theme` + `DirectLinkingClient::can_open_url` + `DirectHapticsClient`
//! 3. Explicit async cancellation (`Tag=3 CallCancel`) AND disconnect cancellation (`pair_disconnect`)
//!    both firing device-side `cancel(req_id)` cleanly and delivering `NveModStatus::Cancelled`
//! 4. Remote `theme_changed` retained event push (`Tag=4 EventPush`) from paired device's
//!    `DirectEventHub::global()` into dev-machine `DirectEventHub`

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nve_abi::{
    ColorScheme, ContrastLevel, HostServiceId, NveModStatus, SurfaceId, SurfaceToken,
    NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_cli::pair_host::{PairByteTransport, PairHostRegistration};
use nve_clipboard::generated::{
    ClipboardAsyncBackend, ClipboardBackend as DirectClipboardOps,
};
use nve_clipboard::{box_clipboard_host_ops, DirectClipboardClient, MemoryClipboard};
use nve_haptics::generated::HapticsBackend as DirectHapticsOps;
use nve_haptics::{box_haptics_backend_host_ops, DirectHapticsClient, MemoryHaptics};
use nve_linking::generated::LinkingBackend as DirectLinkingOps;
use nve_linking::{box_linking_backend_host_ops, DirectLinkingClient, MemoryLinking};
use nve_runtime::{
    nve_runtime_direct_event_sink, DirectDrainScratch, DirectEventHub, DirectSurfaceQueue,
    RuntimeBuilder, WakeBridge,
};
use nve_system_env::generated::SystemEnvBackend as DirectSystemEnvOps;
use nve_system_env::{
    box_system_env_backend_host_ops, decode_system_env_theme_changed,
    emit_system_env_theme_changed, DirectSystemEnvClient, LocaleSnapshot, MemorySystemEnv,
    RawThemeSnapshot, ThemeSnapshot, EVENT_THEME_CHANGED, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nve_wire::{NveWireServer, NveWireServerConfig};

static GLOBAL_REG_LOCK: Mutex<()> = Mutex::new(());

type PendingReadCallback = Box<dyn FnOnce(Result<Option<String>, NveModStatus>) + Send>;

/// Device-side clipboard backend delegating sync calls to `MemoryClipboard` while holding
/// `read_text_async` pending until explicitly cancelled so cancellation E2E is deterministic.
struct PendingCancelClipboard {
    mem: MemoryClipboard,
    pending_started: AtomicUsize,
    cancel_count: AtomicUsize,
    pending_cbs: Mutex<HashMap<u64, PendingReadCallback>>,
    next_tok: AtomicUsize,
}

impl PendingCancelClipboard {
    fn new() -> Self {
        Self {
            mem: MemoryClipboard::new(),
            pending_started: AtomicUsize::new(0),
            cancel_count: AtomicUsize::new(0),
            pending_cbs: Mutex::new(HashMap::new()),
            next_tok: AtomicUsize::new(1),
        }
    }
}

impl DirectClipboardOps for PendingCancelClipboard {
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        nve_clipboard::ClipboardBackend::read_text(&self.mem).map_err(NveModStatus::from)
    }

    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        nve_clipboard::ClipboardBackend::write_text(&self.mem, text).map_err(NveModStatus::from)
    }

    fn has_text(&self) -> Result<bool, NveModStatus> {
        nve_clipboard::ClipboardBackend::has_text(&self.mem).map_err(NveModStatus::from)
    }

    fn clear(&self) -> Result<(), NveModStatus> {
        nve_clipboard::ClipboardBackend::clear(&self.mem).map_err(NveModStatus::from)
    }
}

impl ClipboardAsyncBackend for PendingCancelClipboard {
    fn read_text_async(
        &self,
        on_done: Box<dyn FnOnce(Result<Option<String>, NveModStatus>) + Send>,
    ) -> Option<u64> {
        let tok = self.next_tok.fetch_add(1, Ordering::Relaxed) as u64;
        self.pending_cbs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tok, on_done);
        self.pending_started.fetch_add(1, Ordering::SeqCst);
        Some(tok)
    }

    fn write_text_async(
        &self,
        text: &str,
        on_done: Box<dyn FnOnce(Result<(), NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            nve_clipboard::ClipboardBackend::write_text(&self.mem, text)
                .map_err(NveModStatus::from),
        );
        None
    }

    fn cancel(&self, request_id: u64) {
        if let Some(cb) = self
            .pending_cbs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request_id)
        {
            self.cancel_count.fetch_add(1, Ordering::SeqCst);
            cb(Err(NveModStatus::Cancelled));
        }
    }
}

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cond()
}

#[test]
fn pair_loopback_forwards_32kib_clipboard_system_env_linking_cancel_and_theme_events() {
    let _guard = GLOBAL_REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    DirectEventHub::global().clear_retained();

    // 1. Register device-side local capabilities into `DirectHostRegistry::global()`.
    let device_clip = Arc::new(PendingCancelClipboard::new());
    let device_clip_ops = box_clipboard_host_ops(Arc::clone(&device_clip));
    assert!(device_clip_ops.register_global().is_ok());

    let expected_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0x1122_33FF,
        font_scale_x1000: 1150,
        scale_factor_x100: 200,
    };
    let device_env = Arc::new(MemorySystemEnv::with_initial(
        expected_theme,
        LocaleSnapshot::default(),
    ));
    let device_env_ops = box_system_env_backend_host_ops(device_env);
    assert!(device_env_ops.register_global().is_ok());

    let device_linking = Arc::new(MemoryLinking::new());
    let device_linking_ops = box_linking_backend_host_ops(device_linking);
    assert!(device_linking_ops.register_global().is_ok());

    let device_haptics = Arc::new(MemoryHaptics::new());
    let device_haptics_ops = box_haptics_backend_host_ops(Arc::clone(&device_haptics));
    assert!(device_haptics_ops.register_global().is_ok());

    // 2. Start dev-machine `NveWireServer` + `PairByteTransport` + `PairHostRegistration`.
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let token = "pair-host-e2e-secret-token";
    let mut cfg = NveWireServerConfig::new(bind, bind, token);
    cfg.cert_sans.push("127.0.0.1".to_owned());
    let server = NveWireServer::bind_sync(cfg).expect("bind loopback NveWireServer");

    let dev_event_hub = Arc::new(DirectEventHub::new());
    let dev_surface_tok = SurfaceToken::new(SurfaceId::new(7, 1), 1);
    let dev_queue = Arc::new(DirectSurfaceQueue::new(Arc::new(WakeBridge::new())));
    dev_event_hub.register_surface(dev_surface_tok, Arc::clone(&dev_queue));

    let transport = PairByteTransport::attach_with_event_hub(
        &server,
        Arc::clone(&dev_event_hub),
        Duration::from_secs(5),
    )
    .expect("attach PairByteTransport");
    let reg = PairHostRegistration::new(transport.clone());

    // 3. Connect paired device (`nve_runtime::SurfaceRuntime::pair_connect`) over real loopback.
    let uri = format!(
        "nve://pair?host=127.0.0.1&quic={}&wss={}&token={}&cert_hash={}",
        server.quic_addr().port(),
        server.wss_addr().port(),
        token,
        server.cert_sha256_hex(),
    );
    let mut device_runtime = RuntimeBuilder::new().build();
    device_runtime
        .pair_connect(&uri, token)
        .expect("SurfaceRuntime::pair_connect");
    assert!(
        wait_until(Duration::from_secs(5), || {
            device_runtime.pair_is_connected() && transport.has_connected_peer()
        }),
        "device runtime and dev-machine PairByteTransport must connect over loopback"
    );

    // 4. Dev-machine `DirectClipboardClient` round-trips a 32 KiB UTF-8 payload (8x old 4 KiB cap!).
    let clip_client =
        DirectClipboardClient::from_owned_ops(reg.clipboard_ops(), SurfaceToken::NULL)
            .expect("DirectClipboardClient from PairHostRegistration");
    let payload_32k: String = "Direct-First-Hybrid-FFI-32KiB-🚀-".repeat(1024);
    assert!(payload_32k.len() > 32 * 1024);
    clip_client
        .write_text(&payload_32k)
        .expect("remote 32 KiB clipboard write");
    assert!(clip_client.has_text().expect("remote has_text"));
    assert_eq!(
        clip_client.read_text().expect("remote 32 KiB read_text").as_deref(),
        Some(payload_32k.as_str()),
        "32 KiB clipboard payload must round-trip losslessly across nve pair"
    );
    clip_client.clear().expect("remote clipboard clear");
    assert!(!clip_client.has_text().expect("remote has_text after clear"));

    // 5. Dev-machine `DirectSystemEnvClient`, `DirectLinkingClient`, `DirectHapticsClient`.
    let env_client =
        DirectSystemEnvClient::from_owned_ops(reg.system_env_ops(), SurfaceToken::NULL)
            .expect("DirectSystemEnvClient");
    assert_eq!(
        ThemeSnapshot::from(env_client.get_theme().expect("remote get_theme")),
        expected_theme
    );

    let linking_client =
        DirectLinkingClient::from_owned_ops(reg.linking_ops(), SurfaceToken::NULL)
            .expect("DirectLinkingClient");
    assert!(linking_client
        .can_open_url("https://nve.dev/pair")
        .expect("remote can_open_url"));

    let haptics_client =
        DirectHapticsClient::from_owned_ops(reg.haptics_ops(), SurfaceToken::NULL)
            .expect("DirectHapticsClient");
    haptics_client.selection().expect("remote haptics selection");
    assert_eq!(device_haptics.log().len(), 1);

    // 5b. Oversized reply (> MAX_HOST_RPC_PAYLOAD_BYTES) must return an error CallResp immediately
    //     instead of silently dropping the response and hanging the caller.
    {
        let oversized = "Z".repeat(nve_wire::MAX_HOST_RPC_PAYLOAD_BYTES + 128);
        device_clip.write_text(&oversized).expect("seed oversized device clipboard");
        let err = clip_client
            .read_text()
            .expect_err("oversized remote reply must fail fast with error CallResp");
        assert!(
            matches!(err, NveModStatus::InvalidArg | NveModStatus::Codec),
            "expected InvalidArg/Codec for oversized reply, got {err:?}"
        );
        device_clip.write_text("restored").expect("restore small clipboard");
        assert_eq!(clip_client.read_text().unwrap().as_deref(), Some("restored"));
    }

    // 5c. Surface-scoped push events for an unrelated surface must NOT leak onto this paired peer.
    {
        let other_surface_theme = ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            contrast: ContrastLevel::High,
            reduced_motion: true,
            reduced_transparency: true,
            accent_rgba: 0xDEAD_BEEF,
            font_scale_x1000: 1500,
            scale_factor_x100: 100,
        };
        let unrelated_target = SurfaceToken::new(SurfaceId::new(77, 1), 1);
        assert!(emit_system_env_theme_changed(
            nve_runtime_direct_event_sink(),
            unrelated_target,
            RawThemeSnapshot::from(other_surface_theme),
        )
        .is_ok());
    }

    // 6. Remote `theme_changed` retained event push (device `DirectEventHub::global()` -> dev hub).
    let pushed_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        reduced_transparency: true,
        accent_rgba: 0xFF55_00FF,
        font_scale_x1000: 1000,
        scale_factor_x100: 300,
    };
    assert!(emit_system_env_theme_changed(
        nve_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        RawThemeSnapshot::from(pushed_theme),
    )
    .is_ok());

    let mut received_theme = None;
    let mut scratch = DirectDrainScratch::default();
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = dev_queue.drain_with(
                &mut scratch,
                &mut received_theme,
                |_, _, _, _| false,
                |slot, svc: HostServiceId, ev_id, flags, payload| {
                    if svc == NVE_MOD_SYSTEM_ENV_SERVICE_ID
                        && ev_id == EVENT_THEME_CHANGED
                        && (flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0
                        && let Ok(ev) = decode_system_env_theme_changed(payload)
                    {
                        let snap = ThemeSnapshot::from(ev.snapshot);
                        assert_ne!(
                            snap.accent_rgba, 0xDEAD_BEEF,
                            "unrelated surface-scoped event must never leak onto paired peer"
                        );
                        *slot = Some(snap);
                    }
                    true
                },
            );
            received_theme == Some(pushed_theme)
        }),
        "dev-machine DirectEventHub must receive remote theme_changed push (got {received_theme:?})"
    );

    // 7. Explicit async cancellation (`Tag=3 CallCancel`) cancels device-side pending op cleanly.
    let cancel_res = Arc::new((Mutex::new(None), Condvar::new()));
    let cancel_cb_res = Arc::clone(&cancel_res);
    let cid = clip_client
        .read_text_async(Box::new(move |res| {
            *cancel_cb_res.0.lock().unwrap() = Some(res);
            cancel_cb_res.1.notify_all();
        }))
        .expect("pending async read_text_async must return request id");
    assert!(
        wait_until(Duration::from_secs(5), || {
            device_clip.pending_started.load(Ordering::SeqCst) >= 1
        }),
        "device must receive CallReq for pending read_text_async"
    );
    clip_client.cancel(cid);
    assert!(
        wait_until(Duration::from_secs(5), || {
            device_clip.cancel_count.load(Ordering::SeqCst) >= 1
        }),
        "Tag=3 CallCancel must fire device-side ClipboardAsyncBackend::cancel"
    );
    {
        let mut g = cancel_res.0.lock().unwrap();
        if g.is_none() {
            let (ng, _) = cancel_res
                .1
                .wait_timeout(g, Duration::from_secs(2))
                .unwrap();
            g = ng;
        }
        assert_eq!(g.take(), Some(Err(NveModStatus::Cancelled)));
    }

    // 8. Disconnect cancels in-flight async call on BOTH dev machine AND paired device.
    let disc_res = Arc::new((Mutex::new(None), Condvar::new()));
    let disc_cb_res = Arc::clone(&disc_res);
    let _cid2 = clip_client
        .read_text_async(Box::new(move |res| {
            *disc_cb_res.0.lock().unwrap() = Some(res);
            disc_cb_res.1.notify_all();
        }))
        .expect("second pending async read_text_async");
    assert!(
        wait_until(Duration::from_secs(5), || {
            device_clip.pending_started.load(Ordering::SeqCst) >= 2
        }),
        "device must receive second CallReq before disconnect"
    );
    device_runtime
        .pair_disconnect()
        .expect("SurfaceRuntime::pair_disconnect");
    assert!(
        wait_until(Duration::from_secs(5), || {
            device_clip.cancel_count.load(Ordering::SeqCst) >= 2
        }),
        "disconnecting device runtime must cancel in-flight device async op"
    );
    {
        let mut g = disc_res.0.lock().unwrap();
        if g.is_none() {
            let (ng, _) = disc_res
                .1
                .wait_timeout(g, Duration::from_secs(5))
                .unwrap();
            g = ng;
        }
        assert_eq!(
            g.take(),
            Some(Err(NveModStatus::Cancelled)),
            "dev-machine in-flight call must fail fast with Cancelled on peer disconnect"
        );
    }

    // Teardown cleanly.
    drop(reg);
    server.shutdown();
    DirectEventHub::global().clear_retained();
}

#[test]
fn pair_loopback_tunnels_desktop_menu_and_app_scene_v1_single_surface_rpc() {
    use nve_app_scene::generated::AppSceneBackend as GeneratedAppSceneBackend;
    use nve_app_scene::{
        box_app_scene_backend_host_ops, decode_app_scene_presence_changed,
        decode_app_scene_surface_lifecycle, emit_app_scene_presence_changed,
        emit_app_scene_surface_lifecycle, AppPresence, DirectAppSceneClient, MemoryAppScene,
        SurfaceLifecycleKind, SurfaceOpenSpec, NVE_MOD_APP_SCENE_SERVICE_ID,
    };
    use nve_desktop_menu::generated::DesktopMenuBackend as GeneratedDesktopMenuBackend;
    use nve_desktop_menu::{
        box_desktop_menu_backend_host_ops, decode_desktop_menu_tray_activated,
        emit_desktop_menu_tray_activated, DirectDesktopMenuClient, MemoryDesktopMenu,
        TrayAnchorRect, TrayIconSpec, TrayTrigger, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
    };

    let _guard = GLOBAL_REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    DirectEventHub::global().clear_retained();

    // 1. Register device-side `desktop-menu` (0x0017) & `app-scene` (0x001A) into global registry.
    let device_menu = Arc::new(MemoryDesktopMenu::new());
    let device_menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&device_menu));
    assert!(device_menu_ops.register_global().is_ok());

    let device_scene = Arc::new(MemoryAppScene::new());
    let device_scene_ops = box_app_scene_backend_host_ops(Arc::clone(&device_scene));
    assert!(device_scene_ops.register_global().is_ok());

    // 2. Start dev-machine `NveWireServer` + `PairByteTransport` + `PairHostRegistration`.
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let token = "pair-v1-app-scene-menu-token";
    let mut cfg = NveWireServerConfig::new(bind, bind, token);
    cfg.cert_sans.push("127.0.0.1".to_owned());
    let server = NveWireServer::bind_sync(cfg).expect("bind loopback NveWireServer");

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
    let reg = PairHostRegistration::new(transport.clone());

    // 3. Connect paired device over real loopback.
    let uri = format!(
        "nve://pair?host=127.0.0.1&quic={}&wss={}&token={}&cert_hash={}",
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

    // 4. Tunnel `desktop-menu` (0x0017) RPC calls end-to-end.
    let menu_client =
        DirectDesktopMenuClient::from_owned_ops(reg.desktop_menu_ops(), SurfaceToken::NULL)
            .expect("DirectDesktopMenuClient from PairHostRegistration");
    let menu_caps = menu_client.capabilities().expect("remote menu capabilities");
    assert!(menu_caps.has_system_tray);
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

    // 5. Tunnel `app-scene` (0x001A) RPC calls end-to-end.
    let scene_client =
        DirectAppSceneClient::from_owned_ops(reg.app_scene_ops(), SurfaceToken::NULL)
            .expect("DirectAppSceneClient from PairHostRegistration");
    let scene_caps = scene_client.capabilities().expect("remote app-scene capabilities");
    assert!(scene_caps.supports_multi_surface);
    assert!(scene_caps.supports_app_badge);
    scene_client
        .set_app_presence(AppPresence::Adaptive)
        .expect("remote set_app_presence");
    scene_client
        .set_app_badge(Some("5".to_owned()))
        .expect("remote set_app_badge");
    assert_eq!(device_scene.badge().as_deref(), Some("5"));

    let sid = scene_client
        .open_surface(SurfaceOpenSpec::primary("main", "Paired App", 800.0, 600.0))
        .expect("remote open_surface");
    assert_ne!(sid, 0);
    let displays = scene_client.list_displays().expect("remote list_displays");
    assert!(!displays.is_empty());
    scene_client
        .close_surface(sid, true)
        .expect("remote close_surface");
    assert_eq!(device_scene.open_surface_count(), 0);

    // 6. Error-status propagation across the tunnel (InvalidArg) without dropping the connection.
    assert_eq!(
        scene_client.set_app_badge(Some("bad\0ctl".to_owned())),
        Err(NveModStatus::InvalidArg)
    );
    assert_eq!(
        scene_client.close_surface(9999, true),
        Err(NveModStatus::InvalidArg)
    );
    assert!(scene_client.capabilities().is_ok());

    // 7. Push events (`tray_activated`, `surface_lifecycle`, `presence_changed`) across the tunnel.
    let sink = nve_runtime_direct_event_sink();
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

    let mut seen_tray = false;
    let mut seen_lifecycle = false;
    let mut seen_presence = false;
    let mut scratch = DirectDrainScratch::default();
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = dev_queue.drain_with(
                &mut scratch,
                &mut (&mut seen_tray, &mut seen_lifecycle, &mut seen_presence),
                |_, _, _, _| false,
                |st, svc: HostServiceId, _ev_id, _flags, payload| {
                    if svc == NVE_MOD_DESKTOP_MENU_SERVICE_ID {
                        if let Ok(act) = decode_desktop_menu_tray_activated(payload)
                            && act.tray_id == 7
                            && act.trigger == TrayTrigger::LeftClick
                        {
                            *st.0 = true;
                        }
                    } else if svc == NVE_MOD_APP_SCENE_SERVICE_ID {
                        if let Ok(lc) = decode_app_scene_surface_lifecycle(payload)
                            && lc.surface_id == sid
                            && lc.kind == SurfaceLifecycleKind::Opened
                        {
                            *st.1 = true;
                        } else if let Ok(pr) = decode_app_scene_presence_changed(payload)
                            && pr.presence == AppPresence::Adaptive
                        {
                            *st.2 = true;
                        }
                    }
                    true
                },
            );
            seen_tray && seen_lifecycle && seen_presence
        }),
        "expected tray_activated={seen_tray}, surface_lifecycle={seen_lifecycle}, presence_changed={seen_presence}"
    );

    device_runtime.pair_disconnect().expect("pair_disconnect");
    drop(reg);
    server.shutdown();
    DirectEventHub::global().clear_retained();
}
