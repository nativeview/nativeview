use std::sync::{Arc, Mutex};
use std::time::Duration;

use nativeview_abi::{
    ColorRgba, ColorScheme, EventBatchBuf, LocalAsyncTable, NodeId, NvModStatus, SurfaceId,
    SurfaceToken,
};
use nativeview_backend_tui::terminal::input::{KeyMods, KeyPhase, ProbeReply, TerminalInput};
use nativeview_clipboard::osc52::{extract_query_target, target_matches};
use nativeview_clipboard::{
    ClipboardBackend, ClipboardService, DirectClipboardClient, Osc52Clipboard, Osc52Passthrough,
    Osc52Target, Osc52Transport,
};
use nativeview_system_env::{
    decode_system_env_theme_changed, DirectSystemEnvClient, SystemEnvBackend, ThemeSnapshot,
    EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nv_runtime::direct::{DirectEventHub, DirectSurfaceBinding};
use nv_runtime::WakeBridge;

use crate::cli::LaunchTarget;
use crate::clipboard::Osc52TextExchange;
use crate::dispatch::handle_terminal_input;
use crate::host::{register_global_system_env, AppHost, TuiSystemEnv};

struct MockOsc52Transport {
    written: Mutex<Vec<Vec<u8>>>,
    next_reply: Mutex<Option<String>>,
}

impl MockOsc52Transport {
    fn new(reply: Option<&str>) -> Self {
        Self {
            written: Mutex::new(Vec::new()),
            next_reply: Mutex::new(reply.map(str::to_owned)),
        }
    }
}

impl Osc52Transport for MockOsc52Transport {
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus> {
        self.written.lock().unwrap().push(seq.to_vec());
        Ok(())
    }

    fn query_sequence(
        &self,
        query: &[u8],
        _timeout: Duration,
    ) -> Result<Option<String>, NvModStatus> {
        self.written.lock().unwrap().push(query.to_vec());
        Ok(self.next_reply.lock().unwrap().take())
    }
}

#[test]
fn direct_clipboard_and_system_env_clients_deliver_osc52_and_retained_theme_events() {
    // 1. DirectClipboardClient routed through Osc52Clipboard + global Direct-FFI ops.
    let osc52 = Arc::new(Osc52Clipboard::with_config(
        MockOsc52Transport::new(Some("ZnJvbSBkaXJlY3Q=")),
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    ));
    let clip_service = ClipboardService::new(Arc::clone(&osc52));
    let clip_ops = clip_service.host_ops();
    assert_eq!(clip_ops.register_global(), NvModStatus::Ok);

    // 2. DirectSystemEnvClient + EVENT_THEME_CHANGED routed through TuiSystemEnv + global ops.
    let sys_env = Arc::new(TuiSystemEnv::new(ColorScheme::Dark));
    let _sys_env_guard = register_global_system_env(&sys_env);

    let wake = Arc::new(WakeBridge::new());
    let (binding, _) = DirectSurfaceBinding::new(SurfaceToken::new(SurfaceId::ROOT, 1), wake);
    let env = binding.env();

    // SAFETY: `binding` and registered global host ops outlive `clip_client`.
    let clip_client = unsafe {
        DirectClipboardClient::from_env(env, Arc::new(LocalAsyncTable::new()))
            .expect("global DirectClipboardClient must resolve")
    };
    // SAFETY: `binding` and registered global host ops outlive `env_client`.
    let env_client = unsafe {
        DirectSystemEnvClient::from_env(env, Arc::new(LocalAsyncTable::new()))
            .expect("global DirectSystemEnvClient must resolve")
    };

    // Exercise DirectClipboardClient write -> read (terminal reply) -> timeout fallback.
    clip_client.write_text("hello direct").expect("direct write_text");
    assert_eq!(
        clip_client.read_text().expect("direct read_text").as_deref(),
        Some("from direct")
    );
    assert_eq!(
        clip_client
            .read_text()
            .expect("direct fallback read_text")
            .as_deref(),
        Some("from direct")
    );

    // Observe EVENT_THEME_CHANGED on DirectEventHub::global() (receives retained Dark replay,
    // then live Light update, and NO duplicate on redundant Light).
    let seen = Arc::new(Mutex::new(Vec::<Option<ColorScheme>>::new()));
    let seen_cb = Arc::clone(&seen);
    let obs_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
        move |_target, service_id, event_id, _flags, payload| {
            if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
                && event_id == EVENT_THEME_CHANGED
                && let Ok(ev) = decode_system_env_theme_changed(payload)
            {
                let snap = ThemeSnapshot::from(ev.snapshot);
                seen_cb.lock().unwrap().push(snap.color_scheme);
            }
        },
    ));

    let raw_dark = env_client.get_theme().expect("direct get_theme dark");
    assert_eq!(ThemeSnapshot::from(raw_dark).color_scheme, Some(ColorScheme::Dark));

    let (_, changed_to_light) = sys_env.update_color_scheme(ColorScheme::Light);
    assert!(changed_to_light);
    let raw_light = env_client.get_theme().expect("direct get_theme light");
    assert_eq!(ThemeSnapshot::from(raw_light).color_scheme, Some(ColorScheme::Light));

    let (_, changed_again) = sys_env.update_color_scheme(ColorScheme::Light);
    assert!(!changed_again, "redundant identical ColorScheme must not report changed");

    DirectEventHub::global().remove_observer(obs_id);
    clip_ops.unregister_global();

    let events = seen.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![Some(ColorScheme::Dark), Some(ColorScheme::Light)],
        "expected retained Dark replay + single Light transition (no duplicate on redundant update)"
    );
}

#[test]
fn ctrl_shift_c_avoids_quit_and_late_osc11_does_not_clobber_mode_2031() {
    // Query target extraction + matching covers raw, tmux, screen, clipboard, and primary.
    assert_eq!(extract_query_target(b"\x1b]52;c;?\x1b\\"), "c");
    assert_eq!(extract_query_target(b"\x1b]52;p;?\x07"), "p");
    assert_eq!(
        extract_query_target(b"\x1bPtmux;\x1b\x1b]52;c;?\x1b\x1b\\\x1b\\"),
        "c"
    );
    assert_eq!(
        extract_query_target(b"\x1bP\x1b]52;p;?\x07\x1b\\"),
        "p"
    );
    assert!(target_matches("c", "c"));
    assert!(target_matches("pc", "c"));
    assert!(target_matches("", "c"));
    assert!(!target_matches("p", "c"));

    let mut host = AppHost::open(&LaunchTarget::Demo, 80, 24, ColorScheme::Dark, None, &[]).unwrap();
    let sys_env = TuiSystemEnv::new(ColorScheme::Dark);
    let osc52 = Arc::new(Osc52Clipboard::with_config(
        MockOsc52Transport::new(None),
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    ));
    let mut clipboard = Osc52TextExchange::new(Arc::clone(&osc52));
    let mut batch = EventBatchBuf::new();
    let mut close_buf = EventBatchBuf::new();
    let mut raw_batch = EventBatchBuf::new();
    let mut saved_focus: Option<NodeId> = None;
    let mut mode_2031_active = false;

    // 1. Ctrl+Shift+C must NOT quit the shell.
    let out_shift_c = handle_terminal_input(
        &mut host,
        TerminalInput::Key {
            key: "C".into(),
            code: "KeyC".into(),
            mods: KeyMods::CTRL.union(KeyMods::SHIFT),
            phase: KeyPhase::Press,
        },
        100,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_shift_c.quit, "Ctrl+Shift+C must not quit");

    // 2. Plain Ctrl+C outside editable input quits cleanly.
    let out_ctrl_c = handle_terminal_input(
        &mut host,
        TerminalInput::Key {
            key: "c".into(),
            code: "KeyC".into(),
            mods: KeyMods::CTRL,
            phase: KeyPhase::Press,
        },
        200,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(out_ctrl_c.quit, "plain Ctrl+C outside text input must quit");
    assert!(!out_ctrl_c.suspend);

    // 2b. Ctrl+Shift+Z must NOT suspend; plain Ctrl+Z outside text input suspends on Unix.
    let out_shift_z = handle_terminal_input(
        &mut host,
        TerminalInput::Key {
            key: "Z".into(),
            code: "KeyZ".into(),
            mods: KeyMods::CTRL.union(KeyMods::SHIFT),
            phase: KeyPhase::Press,
        },
        210,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_shift_z.suspend, "Ctrl+Shift+Z must not suspend");
    assert!(!out_shift_z.quit);

    let out_ctrl_z = handle_terminal_input(
        &mut host,
        TerminalInput::Key {
            key: "z".into(),
            code: "KeyZ".into(),
            mods: KeyMods::CTRL,
            phase: KeyPhase::Press,
        },
        220,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert_eq!(
        out_ctrl_z.suspend,
        cfg!(unix),
        "plain Ctrl+Z outside text input must request suspend on Unix"
    );
    assert!(!out_ctrl_z.quit);

    // 3. Unsolicited primary ("p") OSC 52 reply must NOT overwrite clipboard ("c") fallback.
    osc52.fallback().set_text(Some("keep-me".into()));
    let _ = handle_terminal_input(
        &mut host,
        TerminalInput::Osc52 {
            target: "p".into(),
            payload: "d3Jvbmc=".into(),
        },
        300,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert_eq!(osc52.fallback().text().as_deref(), Some("keep-me"));

    // 4. DEC mode 2031 Light sets mode_2031_active, flips polarity + default_bg, and requests OSC 11 re-query.
    let out_light = handle_terminal_input(
        &mut host,
        TerminalInput::ColorScheme(ColorScheme::Light),
        400,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(mode_2031_active);
    assert!(out_light.dirty && out_light.requery_osc11);
    assert!(!host.backend().media_env().dark_mode);
    assert_eq!(host.backend().grid().default_bg(), ColorRgba::WHITE);

    // 5. Late Dark OSC 11 updates default_bg WITHOUT clobbering authoritative mode-2031 Light polarity.
    let dark_bg = ColorRgba::rgb(0x0f, 0x17, 0x2a);
    let out_osc11 = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r: dark_bg.r,
            g: dark_bg.g,
            b: dark_bg.b,
        }),
        500,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(out_osc11.dirty);
    assert_eq!(host.backend().grid().default_bg(), dark_bg);
    assert!(!host.backend().media_env().dark_mode, "late OSC 11 must not clobber mode 2031");
    assert_eq!(sys_env.snapshot().color_scheme, Some(ColorScheme::Light));

    // 6. CSI 14t (WindowPixels) updates cell pixels until CSI 16t (CellPixels) takes precedence.
    let out_win_px = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::WindowPixels {
            height: 480,
            width: 800,
        }),
        600,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(out_win_px.dirty);
    assert_eq!(host.backend().presenter().cell_pixels(), (10, 20));

    let out_cell_px = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::CellPixels {
            height: 22,
            width: 11,
        }),
        700,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(out_cell_px.dirty);
    assert_eq!(host.backend().presenter().cell_pixels(), (11, 22));

    // Redundant CSI 16t and subsequent CSI 14t must both return dirty == false.
    let out_cell_dup = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::CellPixels {
            height: 22,
            width: 11,
        }),
        800,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_cell_dup.dirty);

    let out_win_after = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::WindowPixels {
            height: 384,
            width: 640,
        }),
        900,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_win_after.dirty);
    assert_eq!(host.backend().presenter().cell_pixels(), (11, 22));
}

#[test]
fn pinned_theme_ignores_mode_2031_and_osc11_overrides() {
    let mut host = AppHost::open(&LaunchTarget::Demo, 80, 24, ColorScheme::Light, None, &[]).unwrap();
    let sys_env = TuiSystemEnv::new(ColorScheme::Light);
    let osc52 = Arc::new(Osc52Clipboard::with_config(
        MockOsc52Transport::new(None),
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    ));
    let mut clipboard = Osc52TextExchange::new(Arc::clone(&osc52));
    let mut batch = EventBatchBuf::new();
    let mut close_buf = EventBatchBuf::new();
    let mut raw_batch = EventBatchBuf::new();
    let mut saved_focus: Option<NodeId> = None;
    let mut mode_2031_active = false;
    let initial_bg = host.backend().grid().default_bg();

    let out_2031 = handle_terminal_input(
        &mut host,
        TerminalInput::ColorScheme(ColorScheme::Dark),
        100,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        Some(ColorScheme::Light),
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_2031.dirty && !out_2031.requery_osc11);
    assert!(!host.backend().media_env().dark_mode, "pinned Light must ignore Mode 2031 Dark");
    assert_eq!(sys_env.snapshot().color_scheme, Some(ColorScheme::Light));
    assert_eq!(host.backend().grid().default_bg(), initial_bg);

    let out_osc11 = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r: 0x0f,
            g: 0x17,
            b: 0x2a,
        }),
        200,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        Some(ColorScheme::Light),
        &mut mode_2031_active,
        &mut saved_focus,
    );
    assert!(!out_osc11.dirty);
    assert!(!host.backend().media_env().dark_mode, "pinned Light must ignore Dark OSC 11");
    assert_eq!(sys_env.snapshot().color_scheme, Some(ColorScheme::Light));
    assert_eq!(host.backend().grid().default_bg(), initial_bg);
}

#[test]
fn tui_app_scene_handles_title_quit_capabilities_displays_and_unsupported() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nativeview_app_scene::{
        AppPresence, AppSceneBackend, DirectAppSceneClient, FlyoutAnchorKind, FlyoutEdge,
        FlyoutReanchorSpec, SceneState, ScreenRect, SurfaceOpenSpec,
    };
    use nativeview_engine::Viewport;

    use crate::app_scene::{register_global_app_scene, TuiAppScene};

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let scene = Arc::new(TuiAppScene::new(
        Viewport {
            width: 640.0,
            height: 384.0,
            scale_factor: 1.0,
        },
        Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::AcqRel);
        }),
    ));
    let _guard = register_global_app_scene(&scene);

    let wake_bridge = Arc::new(WakeBridge::new());
    let (binding, _) = DirectSurfaceBinding::new(SurfaceToken::new(SurfaceId::ROOT, 1), wake_bridge);
    // SAFETY: `binding` and `_guard` outlive `client`.
    let client = unsafe {
        DirectAppSceneClient::from_env(binding.env(), Arc::new(LocalAsyncTable::new()))
            .expect("global DirectAppSceneClient must resolve")
    };

    // 1. Single-surface capabilities (all multi-surface/flyout/sheet/pip/badge flags false).
    let caps = client.capabilities().expect("capabilities");
    assert!(!caps.supports_multi_surface);
    assert!(!caps.supports_accessory_mode);
    assert!(!caps.supports_anchored_flyout);
    assert!(!caps.supports_status_item_anchor);
    assert!(!caps.supports_global_positioning);
    assert!(!caps.supports_sheet);
    assert!(!caps.supports_pip);
    assert!(!caps.supports_backdrop_material);
    assert!(!caps.supports_app_badge);

    // 2. Synthetic terminal display tracks viewport updates.
    let displays = client.list_displays().expect("list_displays");
    assert_eq!(displays.len(), 1);
    assert_eq!(displays[0].display_id, 1);
    assert!(displays[0].is_primary);
    assert_eq!(displays[0].bounds_width, 640.0);
    assert_eq!(displays[0].bounds_height, 384.0);
    assert_eq!(displays[0].work_width, 640.0);
    assert_eq!(displays[0].work_height, 384.0);

    scene.update_viewport(Viewport {
        width: 960.0,
        height: 480.0,
        scale_factor: 1.0,
    });
    let updated = client.list_displays().expect("updated list_displays");
    assert_eq!(updated[0].bounds_width, 960.0);
    assert_eq!(updated[0].bounds_height, 480.0);

    // 3. set_surface_title(ROOT, ...) validates, queues title, wakes loop, and feeds OSC 0.
    client
        .set_surface_title(SurfaceId::ROOT.raw(), "Terminal App")
        .expect("set_surface_title ROOT");
    assert_eq!(wakes.load(Ordering::Acquire), 1);
    let queued = scene.take_pending_title().expect("queued title");
    assert_eq!(queued, "Terminal App");
    assert!(scene.take_pending_title().is_none());

    let mut host = AppHost::open(&LaunchTarget::Demo, 80, 24, ColorScheme::Dark, None, &[]).unwrap();
    assert!(host.backend_mut().set_window_title(Some(queued)));
    assert!(host.backend().has_pending_chrome());
    let mut ansi = Vec::new();
    assert!(host.backend_mut().flush_pending_chrome(&mut ansi));
    assert_eq!(ansi, b"\x1b]0;Terminal App\x1b\\");

    // Non-ROOT surface ID and invalid titles return InvalidArg.
    assert_eq!(
        client.set_surface_title(0, "Bad"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_surface_title(2, "Bad"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_surface_title(SurfaceId::ROOT.raw(), "Has\0Nul"),
        Err(NvModStatus::InvalidArg)
    );

    // 4. Unsupported multi-window / flyout / badge methods return Unsupported.
    assert_eq!(
        client.set_app_presence(AppPresence::Accessory),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.set_app_badge(Some("3".into())),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.open_surface(SurfaceOpenSpec::secondary_singleton("s", "S", 200.0, 200.0)),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.toggle_surface(SurfaceOpenSpec::secondary_singleton("s", "S", 200.0, 200.0)),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.focus_surface(SurfaceId::ROOT.raw()),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.set_surface_bounds(SurfaceId::ROOT.raw(), ScreenRect::new(0.0, 0.0, 320.0, 240.0)),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.set_surface_state(SurfaceId::ROOT.raw(), SceneState::Maximized),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.reanchor_flyout(FlyoutReanchorSpec {
            surface_id: 2,
            anchor_kind: FlyoutAnchorKind::ScreenRect,
            anchor_id: 0,
            anchor_rect: Some(ScreenRect::new(0.0, 0.0, 10.0, 10.0)),
            preferred_edge: FlyoutEdge::Bottom,
        }),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        client.respond_close_request(SurfaceId::ROOT.raw(), true),
        Err(NvModStatus::Unsupported)
    );

    // 5. close_surface(non-ROOT) -> InvalidArg; close_surface(ROOT) & request_app_quit -> exit + wake.
    assert_eq!(client.close_surface(2, true), Err(NvModStatus::InvalidArg));
    assert!(!scene.quit_requested());

    client
        .close_surface(SurfaceId::ROOT.raw(), false)
        .expect("close_surface ROOT");
    assert!(scene.quit_requested());
    assert_eq!(wakes.load(Ordering::Acquire), 2);

    // Also test request_app_quit on a fresh instance.
    let wakes2 = Arc::new(AtomicUsize::new(0));
    let wakes2_cb = Arc::clone(&wakes2);
    let scene2 = TuiAppScene::new(
        Viewport {
            width: 320.0,
            height: 192.0,
            scale_factor: 1.0,
        },
        Arc::new(move || {
            wakes2_cb.fetch_add(1, Ordering::AcqRel);
        }),
    );
    assert!(!scene2.quit_requested());
    scene2.request_app_quit().expect("request_app_quit");
    assert!(scene2.quit_requested());
    assert_eq!(wakes2.load(Ordering::Acquire), 1);
}
